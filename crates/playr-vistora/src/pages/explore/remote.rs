use gpui_kit::assets::IconName;
use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, relative, rems,
};

use super::header::keyed_state;
use super::local::grid_for;
use super::types::ExploreRenderInputs;
use crate::components::states::{
    LoadState, empty_state, empty_state_with_icon, error_state, loading_state,
};
use crate::services::catalog_service::ExploreSource;

fn remote_early_state(inputs: &ExploreRenderInputs<'_>, cx: &mut App) -> Option<AnyElement> {
    let remote = inputs.remote;
    if !remote.has_key {
        return Some(keyed_state(
            "explore-remote-no-key",
            "TMDB is not configured",
            Role::Status,
            empty_state_with_icon(
                "TMDB is not configured",
                "Add a TMDB API key in Settings to browse trending and popular titles. Your local library is still available in the Library source.",
                IconName::Compass,
                None,
                cx,
            ),
        ));
    }
    if *remote.state == LoadState::Loading && remote.catalog.is_empty() {
        let list_name = if inputs.source == ExploreSource::Trending {
            "trending titles"
        } else {
            "popular titles"
        };
        return Some(keyed_state(
            "explore-remote-loading",
            "Loading TMDB titles",
            Role::Status,
            loading_state(list_name, cx),
        ));
    }
    None
}

fn remote_catalog(
    inputs: &ExploreRenderInputs<'_>,
    viewport_width: f32,
    cx: &mut App,
) -> Vec<AnyElement> {
    let remote = inputs.remote;
    if remote.catalog.is_empty() {
        let state = if let Some(error) = remote.load_error {
            keyed_state(
                "explore-remote-error",
                "TMDB could not be reached",
                Role::Status,
                error_state(error, cx),
            )
        } else {
            keyed_state(
                "explore-remote-empty",
                "No titles loaded",
                Role::Status,
                empty_state(
                    "No titles loaded",
                    "TMDB returned no titles for this list. Try Load more, or switch source.",
                    cx,
                ),
            )
        };
        return vec![state];
    }
    let visible = inputs
        .filters
        .apply_with_watched(remote.catalog.items(), inputs.watched_keys);
    let mut body: Vec<AnyElement> = if visible.is_empty() {
        vec![keyed_state(
            "explore-remote-filtered-empty",
            "Nothing matches these filters in the loaded results",
            Role::Status,
            empty_state(
                "Nothing matches these filters in the loaded results",
                "Filters apply to loaded pages only. Load more pages, or loosen the filters.",
                cx,
            ),
        )]
    } else {
        vec![grid_for(inputs, &visible, None, viewport_width)]
    };
    if let Some(error) = remote.load_error {
        let label = format!("Couldn’t load the next page: {error}");
        body.push(
            div()
                .id("explore-remote-next-error")
                .role(Role::Note)
                .aria_label(label.clone())
                .test_support()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(label)
                .into_any_element(),
        );
    }
    body
}

fn remote_footer(inputs: &ExploreRenderInputs<'_>, cx: &mut App) -> Option<AnyElement> {
    let remote = inputs.remote;
    if remote.loading_more {
        return Some(
            div()
                .id("explore-remote-loading-more")
                .role(Role::Status)
                .aria_label("Loading more titles")
                .test_support()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Loading more…")
                .into_any_element(),
        );
    }
    if remote.catalog.has_next() || remote.load_error.is_some() {
        let handler = inputs.on_load_more.clone();
        let label = if remote.load_error.is_some() {
            "Retry"
        } else {
            "Load more"
        };
        return Some(
            Button::new("explore-load-more")
                .outline()
                .label(label)
                .accessibility_label(label)
                .on_click(move |_, window, cx| handler(window, cx))
                .into_any_element(),
        );
    }
    if !remote.catalog.is_empty() {
        let total = remote
            .catalog
            .total_pages()
            .unwrap_or_else(|| remote.catalog.page());
        let text = format!("End of list — page {} of {total}.", remote.catalog.page());
        return Some(
            div()
                .id("explore-remote-end")
                .role(Role::Note)
                .aria_label(text.clone())
                .test_support()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element(),
        );
    }
    None
}

pub(super) fn remote_body(
    inputs: &ExploreRenderInputs<'_>,
    viewport_width: f32,
    cx: &mut App,
) -> AnyElement {
    let mut page = v_flex().w_full().min_w_0().gap(rems(1.25));
    if let Some(early) = remote_early_state(inputs, cx) {
        return page.child(early).into_any_element();
    }
    page = page.children(remote_catalog(inputs, viewport_width, cx));
    if let Some(footer) = remote_footer(inputs, cx) {
        page = page.child(footer);
    }
    page.into_any_element()
}

pub(super) fn remote_note(cx: &App) -> AnyElement {
    let text = "Filters applied to the loaded TMDB pages only. Use Load more for the next page.";
    div()
        .id("explore-remote-note")
        .role(Role::Note)
        .aria_label(text)
        .test_support()
        .text_xs()
        .line_height(relative(1.5))
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}
