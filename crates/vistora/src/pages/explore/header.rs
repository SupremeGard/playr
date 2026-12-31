use gpui_kit::base::StyledExt as _;
use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, relative, rems,
};

use super::types::ExploreRenderInputs;
use crate::components::states::LoadState;
use crate::services::catalog_service::ExploreSource;
use crate::services::text::plural;
use crate::theme::{FONT_DISPLAY, TABLET_BREAKPOINT_PX, is_narrow};

pub(super) fn library_subtitle(
    library_len: usize,
    visible_len: Option<usize>,
    loading: bool,
) -> String {
    if loading && library_len == 0 {
        return "Loading your library…".to_string();
    }
    if library_len == 0 {
        return "Your library is empty.".to_string();
    }
    let noun = plural(library_len == 1, "title", "titles");
    match visible_len {
        Some(visible) if visible != library_len => {
            format!("{visible} of {library_len} {noun} in your library.")
        }
        _ => format!("{library_len} {noun} in your library."),
    }
}

pub(super) fn remote_subtitle(
    source: ExploreSource,
    loaded: usize,
    loading: bool,
    has_key: bool,
    has_error: bool,
) -> String {
    let list_name = if source == ExploreSource::Trending {
        "trending"
    } else {
        "popular"
    };
    if !has_key {
        return "TMDB is not configured.".to_string();
    }
    if loading && loaded == 0 {
        return format!("Loading {list_name} titles from TMDB…");
    }
    if loaded == 0 {
        return if has_error {
            "TMDB could not be reached.".to_string()
        } else {
            format!("No {list_name} titles loaded yet.")
        };
    }
    let noun = plural(loaded == 1, "title", "titles");
    format!("{loaded} {list_name} {noun} loaded from TMDB.")
}

pub(super) fn page_subtitle(
    inputs: &ExploreRenderInputs<'_>,
    visible_len: Option<usize>,
) -> String {
    if inputs.source.is_remote() {
        return remote_subtitle(
            inputs.source,
            inputs.remote.catalog.items().len(),
            *inputs.remote.state == LoadState::Loading,
            inputs.remote.has_key,
            inputs.remote.load_error.is_some(),
        );
    }
    library_subtitle(
        inputs.library.len(),
        visible_len,
        *inputs.library_state == LoadState::Loading,
    )
}

pub(super) fn page_header(subtitle: &str, viewport_width: f32, cx: &App) -> AnyElement {
    let title_rems = if is_narrow(viewport_width) {
        2.125
    } else if viewport_width < TABLET_BREAKPOINT_PX {
        2.5625
    } else {
        3.5
    };
    v_flex()
        .gap(rems(0.5))
        .child(
            div()
                .id("movies-heading")
                .role(Role::Heading)
                .aria_label("Movies")
                .test_support()
                .font_family(FONT_DISPLAY)
                .text_size(rems(title_rems))
                .font_bold()
                .line_height(relative(1.05))
                .text_color(cx.theme().foreground)
                .child("Movies"),
        )
        .child(
            div()
                .id("movies-subtitle")
                .role(Role::Note)
                .aria_label(subtitle.to_string())
                .test_support()
                .text_size(rems(0.9375))
                .line_height(relative(1.5))
                .text_color(cx.theme().muted_foreground)
                .child(subtitle.to_string()),
        )
        .into_any_element()
}

pub(super) fn keyed_state(
    id: &str,
    label: &str,
    role: Role,
    child: impl IntoElement,
) -> AnyElement {
    div()
        .id(id.to_string())
        .role(role)
        .aria_label(label.to_string())
        .test_support()
        .w_full()
        .min_w_0()
        .child(child)
        .into_any_element()
}
