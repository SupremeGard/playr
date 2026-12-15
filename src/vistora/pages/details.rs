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
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, rgb, AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, StyledImage as _,
};

use crate::vistora::components::collections::{CollectionAction, CollectionActionHandler};
use crate::vistora::components::poster_card::{cream_button, PlayHandler, WatchlistHandler};
use crate::vistora::components::states::{empty_state_with_icon, loading_state};
use crate::vistora::services::artwork_service;
use crate::vistora::services::collections_service::Collection;
use crate::vistora::services::episode_service::{
    next_unwatched, season_label, season_progress, EpisodeView, SeasonProgress, SeriesEpisodes,
};
use crate::vistora::services::history_service::format_position;
use crate::vistora::services::ratings_service::RatingValue;
use crate::vistora::services::{kind_label_for, MediaKind, MediaRef};
use crate::vistora::theme::{
    HERO_SCRIM, HERO_SCRIM_BOTTOM_END_ALPHA, HERO_SCRIM_LEFT_END_ALPHA, HERO_SCRIM_LEFT_START_ALPHA,
};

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
/// `history_service::resume_positions_from_items`), so the page does no I/O.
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
pub(crate) fn play_button_label(position: Option<u64>) -> String {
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
    cx: &mut App,
) -> impl IntoElement {
    let like_media = media.clone();
    let like = on_rate.clone();
    let dislike_media = media.clone();
    let dislike = on_rate.clone();
    // Ghost on-scrim (B7e): labels caps-transformed at the call site;
    // the sentence-case label fns above stay unchanged for their tests.
    let on_scrim = cx.theme().foreground.alpha(0.85);
    h_flex()
        .gap_2()
        .child(
            Button::new("details-like")
                .ghost()
                .small()
                .text_color(on_scrim)
                .label(like_button_label(rating).to_uppercase())
                .on_click(move |_, window, cx| {
                    like(like_media.clone(), RatingValue::Like, window, cx);
                }),
        )
        .child(
            Button::new("details-dislike")
                .ghost()
                .small()
                .text_color(on_scrim)
                .label(dislike_button_label(rating).to_uppercase())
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
                        .label(collection_toggle_label(is_member).to_uppercase())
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
                    .label("NEW COLLECTION")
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

/// One hero meta fact, in [`render`]'s build order (source · year ·
/// kind · … · rating · genres). The rating rides as its own variant
/// so its chip can carry the amber star icon (Q9) instead of a plain
/// string that happens to look like a rating.
enum MetaEntry {
    Text(String),
    Rating(f64),
}

/// Meta entries as translucent dark pills on the hero scrims, mirroring
/// the Home hero chips (B7c): `background` at 0.55 alpha fill, border
/// token at 0.35 alpha. The rating chip carries `IconName::Star` in
/// primary beside `"{rating:.1}/10"`.
fn meta_row(meta: &[MetaEntry], cx: &mut App) -> impl IntoElement {
    let foreground = cx.theme().foreground;
    let mut row = h_flex().gap_2().flex_wrap();
    for entry in meta {
        let content: AnyElement = match entry {
            MetaEntry::Text(text) => div()
                .text_xs()
                .text_color(foreground)
                .child(text.clone())
                .into_any_element(),
            MetaEntry::Rating(rating) => h_flex()
                .items_center()
                .gap_1()
                .child(
                    Icon::new(IconName::Star)
                        .size_3()
                        .text_color(cx.theme().primary),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(foreground)
                        .child(format!("{rating:.1}/10")),
                )
                .into_any_element(),
        };
        row = row.child(
            div()
                .rounded_full()
                .bg(cx.theme().background.alpha(0.55))
                .border_1()
                .border_color(cx.theme().border.alpha(0.35))
                .px_2()
                .py_0p5()
                .child(content),
        );
    }
    row
}

/// Play / watchlist / report actions on the hero scrims (B7e): cream
/// Play (B6 A15 hero scope), watchlist as the on-scrim dark outline
/// below (B7c hero-DETAILS pattern), report as a ghost. Labels are
/// caps-transformed at this call site; `play_button_label` stays
/// sentence-case for its own tests.
fn action_row(
    media: &MediaRef,
    in_watchlist: bool,
    play_label: &str,
    on_play: &PlayHandler,
    on_toggle_watchlist: &WatchlistHandler,
    on_report: &ReportHandler,
    cx: &mut App,
) -> impl IntoElement {
    let can_play = media.play_target.is_some();
    let play_media = media.clone();
    let play = on_play.clone();
    let watch_media = media.clone();
    let watch = on_toggle_watchlist.clone();
    let report_media = media.clone();
    let report = on_report.clone();
    let foreground = cx.theme().foreground;
    let background = cx.theme().background;
    h_flex()
        .gap_2()
        .child(
            cream_button("details-play", cx)
                .icon(IconName::Play)
                .label(play_label.to_uppercase())
                .disabled(!can_play)
                .on_click(move |_, window, cx| play(play_media.clone(), window, cx)),
        )
        .child(
            // On-scrim outline (B7c hero-DETAILS pattern): instance
            // bg/text/border refinements win at rest over the variant.
            Button::new("details-watchlist")
                .outline()
                .bg(background.alpha(0.45))
                .text_color(foreground)
                .border_color(foreground.alpha(0.35))
                .label(if in_watchlist {
                    "REMOVE FROM WATCHLIST"
                } else {
                    "ADD TO WATCHLIST"
                })
                .on_click(move |_, window, cx| watch(watch_media.clone(), window, cx)),
        )
        .child(
            Button::new("details-report")
                .ghost()
                .icon(IconName::Flag)
                .text_color(foreground.alpha(0.85))
                .label("REPORT ADULT CONTENT")
                .on_click(move |_, window, cx| report(report_media.clone(), window, cx)),
        )
}

/// Title + meta + overview + cast/director + actions block, anchored
/// bottom-left over the hero artwork/scrims (B7e flush hero, both the
/// artwork and no-art branches).
#[allow(
    clippy::too_many_arguments,
    reason = "info_block is the hero bottom-left block: it forwards media/meta, watchlist+rating state, play label, and the play/watchlist/rate/report handlers verbatim from render_hero (same signature)"
)]
fn info_block(
    media: &MediaRef,
    meta: &[MetaEntry],
    in_watchlist: bool,
    rating: Option<RatingValue>,
    play_label: &str,
    on_play: &PlayHandler,
    on_toggle_watchlist: &WatchlistHandler,
    on_rate: &RatingHandler,
    on_report: &ReportHandler,
    cx: &mut App,
) -> impl IntoElement {
    let foreground = cx.theme().foreground;
    // B4 title measure: 44px bold (details.svg title font-size="44")
    // = rems(2.75) at the 16px base.
    let title = div()
        .text_size(gpui_kit::rems(2.75))
        .font_bold()
        .line_clamp(2)
        .overflow_hidden()
        .text_color(foreground)
        .child(media.title.clone());
    let mut block = v_flex().gap_3().child(title).child(meta_row(meta, cx));
    if !media.overview.is_empty() {
        block = block.child(
            div()
                .text_sm()
                .line_clamp(3)
                .overflow_hidden()
                .max_w(gpui_kit::rems(40.))
                .text_color(foreground.alpha(0.85))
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
                            // Was muted_foreground; on the scrims the
                            // people line takes overview-strength fg.
                            .text_color(foreground.alpha(0.85))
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
            cx,
        ))
        .child(rating_row(media, rating, on_rate, cx))
}

/// Flush full-bleed hero (B4 verdict, B7e): artwork (backdrop
/// preferred over poster, as before — the poster now fills the hero
/// instead of sitting in a side panel) or the designed
/// gradient+watermark no-art fallback, under left/bottom scrims,
/// with the info block anchored bottom-left. Layout and content are
/// identical in both branches; only the background layer swaps.
#[allow(
    clippy::too_many_arguments,
    reason = "render_hero shares info_block's exact DTO+handler signature (media/meta, watchlist+rating, play label, play/watchlist/rate/report handlers) because only the background layer swaps between artwork and no-art branches"
)]
fn render_hero(
    media: &MediaRef,
    meta: &[MetaEntry],
    in_watchlist: bool,
    rating: Option<RatingValue>,
    play_label: &str,
    on_play: &PlayHandler,
    on_toggle_watchlist: &WatchlistHandler,
    on_rate: &RatingHandler,
    on_report: &ReportHandler,
    cx: &mut App,
) -> impl IntoElement {
    let foreground = cx.theme().foreground;
    let artwork = media
        .backdrop_path
        .as_ref()
        .or(media.poster_path.as_ref())
        .cloned();
    let background_layer = artwork.map_or_else(
        || {
            // No-artwork fallback (home-noart pattern): diagonal
            // sidebar→secondary gradient (135deg, as the Home hero
            // fallback) plus a giant watermark initial at 310px
            // (details-series.svg measure) = rems(19.375), clipped
            // by the hero's overflow.
            let initial = media
                .title
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('•')
                .to_uppercase()
                .to_string();
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .bg(gpui_kit::linear_gradient(
                    135.,
                    gpui_kit::linear_color_stop(cx.theme().sidebar, 0.),
                    gpui_kit::linear_color_stop(cx.theme().secondary, 1.),
                ))
                .child(
                    div()
                        .absolute()
                        .right_12()
                        .bottom_6()
                        .text_size(gpui_kit::rems(19.375))
                        .font_bold()
                        .text_color(foreground.alpha(0.08))
                        .child(initial),
                )
                .into_any_element()
        },
        |path| {
            gpui_kit::img(path)
                .absolute()
                .inset_0()
                .w_full()
                .h_full()
                .object_fit(gpui_kit::ObjectFit::Cover)
                .into_any_element()
        },
    );
    div()
        // B4 hero measure: the details.svg hero rect is 340px tall
        // = rems(21.25) at the 16px base (drawn inset there; the
        // owner verdict flushes it full-bleed like the Home hero).
        // Minimum height, not fixed (issue #80 B7f): the in-flow
        // content wrapper below grows the hero past 340px when the
        // full info stack (title + overview + cast/director + two
        // action rows) needs more, instead of clipping at the top
        // under `justify_end`. `justify_end` sits on this flex
        // container (not on an `h_full` wrapper): a percentage
        // `min_h_full` wrapper would resolve against this
        // content-sized parent's indefinite height, while the flex
        // owner heights the container at `max(min_h, content)` and
        // bottom-anchors the wrapper whenever the `min_h` wins.
        // Absolute layers (`inset_0`) size against the final,
        // possibly grown, container box.
        .relative()
        .flex()
        .flex_col()
        .justify_end()
        .min_h(gpui_kit::rems(21.25))
        .overflow_hidden()
        .child(background_layer)
        // Left scrim (90deg): HERO_SCRIM .88→.10 (two-stop API; the
        // frame's .58 mid stop has no GPUI equivalent).
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(gpui_kit::linear_gradient(
                    90.,
                    gpui_kit::linear_color_stop(
                        rgb(HERO_SCRIM).alpha(HERO_SCRIM_LEFT_START_ALPHA),
                        0.,
                    ),
                    gpui_kit::linear_color_stop(
                        rgb(HERO_SCRIM).alpha(HERO_SCRIM_LEFT_END_ALPHA),
                        1.,
                    ),
                )),
        )
        // Bottom scrim (180deg): transparent→.52.
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(gpui_kit::linear_gradient(
                    180.,
                    gpui_kit::linear_color_stop(rgb(HERO_SCRIM).alpha(0.), 0.),
                    gpui_kit::linear_color_stop(
                        rgb(HERO_SCRIM).alpha(HERO_SCRIM_BOTTOM_END_ALPHA),
                        1.,
                    ),
                )),
        )
        .child(
            v_flex()
                .relative()
                .p_8()
                .child(info_block(
                    media,
                    meta,
                    in_watchlist,
                    rating,
                    play_label,
                    on_play,
                    on_toggle_watchlist,
                    on_rate,
                    on_report,
                    cx,
                )),
        )
}

/// Render details for `media` (`None` → empty state).
// DTO + handler params are passed directly (see home.rs rationale).
// The resume map is the app-built std `HashMap` (history_service), not a
// caller-chosen hasher, hence the implicit-hasher allowance.
#[allow(
    clippy::too_many_arguments,
    clippy::implicit_hasher,
    reason = "DTO+handler params passed directly (see home.rs rationale): media/episodes DTOs, resume map, collections and inputs, plus collection/play/watchlist/rate/report handlers; resume_positions is the std HashMap built by history_service::resume_positions_from_items, not a caller-chosen hasher"
)]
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
    let Some(media) = media else {
        // No hero without a title: the empty state keeps the plain
        // padded page (B7e flush restructure applies only to `Some`).
        return v_flex().gap_4().p_6().child(empty_state_with_icon(
            "No title selected",
            "Open a movie or series from Home, Explore or Search to see its details here.",
            IconName::Clapperboard,
            None,
            cx,
        ));
    };

    let mut meta = vec![MetaEntry::Text(media.source_label.clone())];
    if let Some(year) = media.year {
        meta.push(MetaEntry::Text(year.to_string()));
    }
    meta.push(MetaEntry::Text(kind_label_for(media.kind).to_string()));
    if let Some(episode) = &media.episode_label {
        meta.push(MetaEntry::Text(episode.clone()));
    }
    if let Some(quality) = media.quality {
        meta.push(MetaEntry::Text(format!("{quality}p")));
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

    let play_label = play_button_label(resume_position(
        resume_positions,
        media.episode_label.as_deref(),
    ));

    // Flush hero (B7e, B7c home pattern): the outer column carries
    // no page padding so the hero spans the full content width;
    // everything below it sits in one padded inner column.
    let mut page = v_flex().gap_4();
    let mut body = v_flex().gap_4().px_6().pb_6();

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
        body = body.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("No playable source confirmed for this entry yet. Metadata hits become playable only after the backend resolves them."),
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
    // Issue #59: add/remove this title in the user's collections (the
    // section always offers create-and-add, never a dead control).
    body = body.child(collections_section(
        media,
        collections,
        collection_new_name_input,
        on_collection,
        cx,
    ));
    if matches!(
        media.kind,
        MediaKind::Series | MediaKind::Season | MediaKind::Episode
    ) {
        body = body.child(render_episodes(
            media,
            episodes,
            episodes_loading,
            episodes_error,
            resume_positions,
            &on_play,
            cx,
        ));
    }
    body = body.child(
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("Episode lists, watched status and next episode come from your play history and TVMaze."),
    );
    page.child(body)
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
/// the blocking `fetch`). `None` (no URL, or no cache hit) renders
/// the designed gradient+initial tile (B7e/B4) in the same slot.
fn episode_thumbnail_path(episode: &EpisodeView) -> Option<PathBuf> {
    episode.image.as_deref().and_then(artwork_service::cached)
}

/// Episode tile, always rendered (B7e/B4 choice 5): B4 measure
/// 80×45px = rems(5)×rems(2.8125). A cached moderated still
/// (issue #24, see `episode_thumbnail_path`) covers the tile;
/// otherwise the designed fallback — a 180deg sidebar→secondary
/// gradient with the centred series initial at 35% foreground
/// (details-series.svg tiles: 20px bold "D" at opacity 0.35).
/// Never a remote URL, never a bare empty slot.
fn episode_tile(media: &MediaRef, episode: &EpisodeView, cx: &mut App) -> AnyElement {
    episode_thumbnail_path(episode).map_or_else(
        || {
            let initial = media
                .title
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('•')
                .to_uppercase()
                .to_string();
            div()
                .w(gpui_kit::rems(5.))
                .h(gpui_kit::rems(2.8125))
                .flex_shrink_0()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .bg(gpui_kit::linear_gradient(
                    180.,
                    gpui_kit::linear_color_stop(cx.theme().sidebar, 0.),
                    gpui_kit::linear_color_stop(cx.theme().secondary, 1.),
                ))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(gpui_kit::rems(1.25))
                        .font_bold()
                        .text_color(cx.theme().foreground.alpha(0.35))
                        .child(initial),
                )
                .into_any_element()
        },
        |thumb_path| {
            div()
                .w(gpui_kit::rems(5.))
                .h(gpui_kit::rems(2.8125))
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
                )
                .into_any_element()
        },
    )
}

/// One episode row: thumbnail tile (cached still when present, else
/// the B4 gradient+series-initial tile), number, title, watched
/// marker, and per-episode Play (same SxxExx target token as "Play
/// next episode") when the series has a confirmed playable source.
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
    row = row.child(episode_tile(media, episode, cx));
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
        // B4 choice 8: amber semibold marker (was muted plain xs).
        row = row.child(
            div()
                .flex_shrink_0()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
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
            .label("PLAY")
            .on_click(move |_, window, cx| play(ep_media.clone(), window, cx)),
        );
    }
    row
}

/// `"Next up: S{season:02}E{episode:02}"`, plus ` — {title}` only when
/// a title is present (mirrors player.rs's `up_next_label` shape).
fn next_up_label(season: u32, episode: u32, title: Option<&str>) -> String {
    title.filter(|title| !title.trim().is_empty()).map_or_else(
        || format!("Next up: S{season:02}E{episode:02}"),
        |title| format!("Next up: S{season:02}E{episode:02} — {title}"),
    )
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
        let mut next_row = h_flex().gap_3().child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child(next_up_label(
                    next.season,
                    next.episode,
                    next.title.as_deref(),
                )),
        );
        // Playable only when the series itself has a confirmed source;
        // the SxxExx token in the target lets the backend pick the episode.
        if media.play_target.is_some() {
            let next_media = episode_media_ref(media, next.season, next.episode);
            let play = on_play.clone();
            next_row = next_row.child(
                // Cream extended to Play-next (B4 choice 1 / B6 A15):
                // shared cream_button pattern, caps label, id kept.
                cream_button("details-next-episode", cx)
                    .small()
                    .icon(IconName::Play)
                    .label("PLAY NEXT EPISODE")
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

    #[test]
    fn next_up_label_includes_title_when_present() {
        assert_eq!(
            next_up_label(1, 3, Some("The Night Shift")),
            "Next up: S01E03 — The Night Shift"
        );
    }

    #[test]
    fn next_up_label_omits_title_when_absent_or_empty() {
        assert_eq!(next_up_label(1, 3, None), "Next up: S01E03");
        assert_eq!(next_up_label(1, 3, Some("")), "Next up: S01E03");
        assert_eq!(next_up_label(2, 11, None), "Next up: S02E11");
    }
}
