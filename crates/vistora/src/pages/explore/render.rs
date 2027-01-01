use gpui_kit::base::v_flex;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, rems};

use super::header::{page_header, page_subtitle};
use super::local::{library_body, visible_library_items};
use super::remote::{remote_body, remote_note};
use super::types::ExploreRenderInputs;
use crate::pages::explore_filters::{PrimaryControlsInputs, primary_controls};
use crate::services::MediaRef;
use crate::services::catalog_service::available_genres;
use crate::theme::{is_narrow, page_bottom_padding_rems, page_padding_rems};

pub(crate) fn render(inputs: &ExploreRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let viewport_width = inputs.viewport_width;
    let padding_rems = page_padding_rems(viewport_width);
    let narrow = is_narrow(viewport_width);
    let source_items: &[MediaRef] = if inputs.source.is_remote() {
        inputs.remote.catalog.items()
    } else {
        inputs.library
    };
    let genre_items: Vec<MediaRef> = source_items
        .iter()
        .filter(|media| inputs.filters.kind.allows(media))
        .cloned()
        .collect();
    let genres = available_genres(&genre_items);
    let library_visible = (!inputs.source.is_remote()).then(|| visible_library_items(inputs));
    let subtitle = page_subtitle(inputs, library_visible.as_ref().map(Vec::len));
    let mut page = v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(if narrow { 1.5 } else { 2.0 }))
        .px(rems(padding_rems))
        .pt(rems(2.0))
        .pb(rems(page_bottom_padding_rems(viewport_width)))
        .child(page_header(&subtitle, viewport_width, cx))
        .child(primary_controls(
            &PrimaryControlsInputs {
                source: inputs.source,
                filters: &inputs.filters,
                available_genres: &genres,
                query_input: inputs.query_input,
                filters_focus: inputs.filters_focus,
                presets: inputs.presets,
                preset_name_input: inputs.preset_name_input,
                on_save_preset: inputs.on_save_preset,
                on_delete_preset: inputs.on_delete_preset,
                viewport_width,
                filters_visible: inputs.filters_visible,
                active_filter_count: inputs.filters.active_filter_count(),
                on_set_source: &inputs.on_set_source,
                on_set_filters: &inputs.on_set_filters,
                on_toggle_filters: inputs.on_toggle_filters,
            },
            narrow,
            cx,
        ));
    if inputs.source.is_remote() {
        page = page
            .child(remote_note(cx))
            .child(remote_body(inputs, viewport_width, cx));
    } else {
        let visible = library_visible.as_deref().unwrap_or(&[]);
        page = page.child(library_body(inputs, visible, viewport_width, cx));
    }
    page
}
