use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, img, rems,
};

use crate::components::controls::{chip, pill, popover_panel, primary_button, secondary_button};
use crate::components::poster_card::{OpenHandler, PlayHandler};
use crate::services::{MediaKind, MediaRef};
use crate::state::search_state::{SearchState, SearchSubmitPlan, plan_search_submit};
use crate::theme::{SEARCH_THUMB_HEIGHT_REMS, SEARCH_THUMB_WIDTH_REMS};

/// Recent-search activation: fills the top-bar field with the chosen
/// query and submits it.
pub(crate) type RecentHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// Clear-recents activation: drops every recorded search query.
/// Distinct from the palette's own recent commands.
pub(crate) type ClearRecentsHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) type PlayLinkHandler = Rc<dyn Fn(String, &mut Window, &mut App)>;

pub(crate) type DownloadLinkHandler = Rc<dyn Fn(String, &mut Window, &mut App)>;

const MAX_RESULTS: usize = 6;

pub(crate) struct SearchPanelInputs<'a> {
    pub(crate) query: &'a str,
    pub(crate) state: &'a SearchState,
    pub(crate) results: &'a [MediaRef],
    pub(crate) recents: &'a [String],
    pub(crate) local_items: &'a [MediaRef],
    pub(crate) on_recent: RecentHandler,
    pub(crate) on_clear_recents: ClearRecentsHandler,
    pub(crate) on_open: OpenHandler,
    pub(crate) on_play: PlayHandler,
    pub(crate) on_play_link: PlayLinkHandler,
    pub(crate) on_download_link: DownloadLinkHandler,
}

pub(crate) fn render(inputs: &SearchPanelInputs<'_>, cx: &mut App) -> AnyElement {
    let query = inputs.query.trim();
    let mut panel = popover_panel(cx).w_full().gap_1().p_2();
    panel = if query.is_empty() {
        render_recent_body(panel, inputs, cx)
    } else {
        render_query_body(panel, query, inputs, cx)
    };
    panel.id("search-panel").test_support().into_any_element()
}

fn render_recent_body(
    mut panel: gpui_kit::Div,
    inputs: &SearchPanelInputs<'_>,
    cx: &mut App,
) -> gpui_kit::Div {
    panel = panel.child(section_label("Recent searches", cx));
    if inputs.recents.is_empty() {
        panel = panel.child(
            div()
                .id("search-panel-no-recents")
                .role(gpui_kit::Role::Status)
                .aria_label("No recent searches yet.")
                .test_support()
                .px_2()
                .pb_1()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No recent searches yet."),
        );
    } else {
        for recent in inputs.recents.iter().take(MAX_RESULTS) {
            let on_recent = inputs.on_recent.clone();
            let value = recent.clone();
            let row = secondary_button(format!("search-panel-recent-{value}"), cx)
                .w_full()
                .h(rems(2.5))
                .px_2()
                .accessibility_label(format!("Search {value}"))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .justify_start()
                        .child(
                            Icon::new(IconName::Clock)
                                .size_4()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_sm()
                                .text_color(cx.theme().foreground)
                                .text_ellipsis()
                                .child(recent.clone()),
                        ),
                )
                .on_click(move |_, window, cx| on_recent(&value, window, cx));
            panel = panel.child(row);
        }
        let on_clear = inputs.on_clear_recents.clone();
        panel = panel.child(h_flex().pt_1().child(chip(
            "search-panel-clear-recents",
            "Clear recent searches",
            false,
            move |_, window, cx| on_clear(window, cx),
            cx,
        )));
    }
    panel.child(
        div()
            .id("search-panel-paste-tip")
            .role(gpui_kit::Role::Note)
            .aria_label("Tip: paste a link or file path to play it")
            .test_support()
            .px_2()
            .pt_1()
            .text_size(rems(0.75))
            .text_color(cx.theme().muted_foreground)
            .child("Tip: paste a link or file path to play it"),
    )
}

fn render_query_body(
    mut panel: gpui_kit::Div,
    query: &str,
    inputs: &SearchPanelInputs<'_>,
    cx: &mut App,
) -> gpui_kit::Div {
    let direct = matches!(plan_search_submit(query), SearchSubmitPlan::Direct { .. });
    if direct {
        panel = append_direct_link_prompt(panel, query, inputs, cx);
    }
    let ready_for_query = matches!(
        inputs.state,
        SearchState::Ready { query: ready, .. } if ready == query
    );
    if !ready_for_query {
        return render_non_ready_body(panel, query, inputs, cx);
    }
    render_ready_body(panel, query, direct, inputs, cx)
}

fn append_direct_link_prompt(
    mut panel: gpui_kit::Div,
    query: &str,
    inputs: &SearchPanelInputs<'_>,
    cx: &mut App,
) -> gpui_kit::Div {
    let on_play_link = inputs.on_play_link.clone();
    let target = query.to_string();
    panel = panel.child(
        primary_button("search-panel-play-link", cx)
            .w_full()
            .icon(IconName::Play)
            .label("Play this link")
            .on_click(move |_, window, cx| on_play_link(target.clone(), window, cx)),
    );
    if crate::services::downloads_service::is_download_direct(query) {
        let on_download_link = inputs.on_download_link.clone();
        let download_target = query.to_string();
        panel = panel.child(
            secondary_button("search-panel-download-link", cx)
                .w_full()
                .icon(IconName::Download)
                .label("Download this link")
                .accessibility_label("Download this link")
                .on_click(move |_, window, cx| {
                    on_download_link(download_target.clone(), window, cx);
                }),
        );
    }
    panel.child(
        div()
            .px_2()
            .text_size(rems(0.75))
            .text_color(cx.theme().muted_foreground)
            .text_ellipsis()
            .child(truncate_display(query, 64)),
    )
}

fn render_non_ready_body(
    mut panel: gpui_kit::Div,
    query: &str,
    inputs: &SearchPanelInputs<'_>,
    cx: &mut App,
) -> gpui_kit::Div {
    let local = local_matches(inputs.local_items, query);
    if !local.is_empty() {
        panel = panel.child(section_label("In your library", cx));
        for media in &local {
            panel = panel.child(render_result_row(media, false, inputs, cx));
        }
    }
    if let SearchState::Failed {
        query: failed,
        message,
    } = inputs.state
        && failed == query
    {
        return panel.child(
            div()
                .px_2()
                .py_1()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(message.clone()),
        );
    }
    let status_text = if local.is_empty() {
        "Searching your library and catalog…"
    } else {
        "Searching all sources…"
    };
    panel.child(
        div()
            .px_2()
            .py_1()
            .text_size(rems(0.75))
            .text_color(cx.theme().muted_foreground)
            .child(status_text),
    )
}

fn render_ready_body(
    mut panel: gpui_kit::Div,
    query: &str,
    direct: bool,
    inputs: &SearchPanelInputs<'_>,
    cx: &mut App,
) -> gpui_kit::Div {
    if inputs.results.is_empty() {
        if direct {
            return panel;
        }
        return panel.child(
            div()
                .px_2()
                .py_1()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No match in your library. Try another title, or paste a link."),
        );
    }
    panel = panel.child(section_label("Results", cx));
    let results: Vec<MediaRef> = inputs.results.iter().take(MAX_RESULTS).cloned().collect();
    for media in &results {
        let is_direct = direct && media.play_target.as_deref() == Some(query);
        panel = panel.child(render_result_row(media, is_direct, inputs, cx));
    }
    panel
}

pub(crate) fn local_matches<'a>(items: &'a [MediaRef], query: &str) -> Vec<&'a MediaRef> {
    let needle = playr::backend::normalize(query);
    if needle.is_empty() {
        return Vec::new();
    }
    items
        .iter()
        .filter(|media| playr::backend::normalize(&media.title).contains(&needle))
        .take(MAX_RESULTS)
        .collect()
}

fn render_result_row(
    media: &MediaRef,
    is_direct: bool,
    inputs: &SearchPanelInputs<'_>,
    cx: &mut App,
) -> Button {
    let meta = result_meta(media);
    let kind = pill(type_label(media.kind), cx);
    let thumb = poster_thumb(media, cx);
    let mut row = Button::new(format!("search-panel-result-{}", media.id))
        .ghost()
        .w_full()
        .min_h(rems(3.75))
        .px_2()
        .py_1()
        .rounded(cx.theme().radius)
        .accessibility_label(format!(
            "{} {} {}",
            media.title,
            type_label(media.kind),
            meta
        ))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap_3()
                .justify_start()
                .child(thumb)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(rems(0.125))
                        .items_start()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap_2()
                                .justify_start()
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(cx.theme().foreground)
                                        .text_ellipsis()
                                        .child(media.title.clone()),
                                )
                                .child(kind),
                        )
                        .when(!meta.is_empty(), |this| {
                            this.child(
                                div()
                                    .text_size(rems(0.75))
                                    .text_color(cx.theme().muted_foreground)
                                    .text_ellipsis()
                                    .child(meta),
                            )
                        }),
                ),
        );
    if is_direct {
        let on_play = inputs.on_play.clone();
        let target = media.clone();
        row = row.on_click(move |_, window, cx| on_play(target.clone(), window, cx));
    } else {
        let on_open = inputs.on_open.clone();
        let target = media.clone();
        row = row.on_click(move |_, window, cx| on_open(target.clone(), window, cx));
    }
    row
}

fn poster_thumb(media: &MediaRef, cx: &mut App) -> AnyElement {
    let layer = media.poster_path.as_ref().map_or_else(
        || {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Clapperboard)
                        .size_4()
                        .text_color(cx.theme().muted_foreground),
                )
                .into_any_element()
        },
        |path| {
            img(path.clone())
                .absolute()
                .inset_0()
                .w_full()
                .h_full()
                .object_fit(gpui_kit::ObjectFit::Cover)
                .into_any_element()
        },
    );
    div()
        .relative()
        .w(rems(SEARCH_THUMB_WIDTH_REMS))
        .h(rems(SEARCH_THUMB_HEIGHT_REMS))
        .flex_shrink_0()
        .rounded(rems(0.375))
        .overflow_hidden()
        .bg(cx.theme().secondary)
        .child(layer)
        .into_any_element()
}

fn section_label(label: &str, cx: &App) -> impl IntoElement {
    let id = format!(
        "search-panel-label-{}",
        label.to_ascii_lowercase().replace(' ', "-")
    );
    v_flex().px_2().pt_1().pb_0p5().child(
        div()
            .id(id)
            .aria_label(label.to_string())
            .test_support()
            .text_size(rems(0.75))
            .font_semibold()
            .text_color(cx.theme().muted_foreground)
            .child(label.to_string()),
    )
}

#[must_use]
pub(crate) const fn type_label(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Movie => "Movie",
        MediaKind::Series => "Series",
        MediaKind::Season => "Season",
        MediaKind::Episode => "Episode",
        MediaKind::LocalVideo => "Local video",
        MediaKind::LocalAudio => "Audio",
        MediaKind::ExternalRef => "Stream",
        MediaKind::Generic => "Title",
    }
}

#[must_use]
pub(crate) fn result_meta(media: &MediaRef) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(year) = media.year {
        parts.push(year.to_string());
    }
    if !media.genres.is_empty() {
        parts.push(
            media
                .genres
                .iter()
                .take(2)
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    if parts.is_empty() && !media.source_label.is_empty() {
        parts.push(media.source_label.clone());
    }
    parts.join(" · ")
}

#[must_use]
pub(crate) fn truncate_display(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::{result_meta, truncate_display, type_label};
    use crate::services::{MediaKind, MediaRef};

    #[test]
    fn type_labels_cover_every_kind() {
        assert_eq!(type_label(MediaKind::Movie), "Movie");
        assert_eq!(type_label(MediaKind::Series), "Series");
        assert_eq!(type_label(MediaKind::Episode), "Episode");
        assert_eq!(type_label(MediaKind::ExternalRef), "Stream");
        assert_eq!(type_label(MediaKind::Generic), "Title");
    }

    #[test]
    fn result_meta_joins_year_and_first_two_genres() {
        let media = MediaRef {
            year: Some(2024),
            genres: vec![
                "Sci-Fi".to_string(),
                "Drama".to_string(),
                "Extra".to_string(),
            ],
            ..MediaRef::default()
        };
        assert_eq!(result_meta(&media), "2024 · Sci-Fi, Drama");
        let source_only = MediaRef {
            source_label: "Local Library".to_string(),
            ..MediaRef::default()
        };
        assert_eq!(result_meta(&source_only), "Local Library");
        assert_eq!(result_meta(&MediaRef::default()), "");
    }

    #[test]
    fn truncate_display_respects_character_budget() {
        assert_eq!(truncate_display("short", 10), "short");
        assert_eq!(truncate_display("0123456789abcdef", 8), "0123456…");
        assert_eq!(truncate_display("magnet:?xt=abcdef", 12), "magnet:?xt=…");
    }
}
