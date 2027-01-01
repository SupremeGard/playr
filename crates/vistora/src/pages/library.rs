mod duplicates;
mod highlights;
mod series;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div, rems,
};

use crate::components::collections::{
    CollectionActionHandler, CollectionSummary, collections_library_section,
};
use crate::components::filter_bar::{DeletePresetHandler, SavePresetHandler, SetFiltersHandler};
use crate::components::page_chrome::heading_block;
use crate::components::poster_card::{OpenHandler, WatchlistHandler};
use crate::components::sidebar::SelectHandler;
use crate::components::states::{LoadState, empty_state, empty_state_with_icon, loading_state};
use crate::services::MediaRef;
use crate::services::catalog_service::{CatalogFilters, FilterPreset};
use crate::services::history_service::HistoryItem;
use crate::services::library_service::{ScanProgress, ScanReport};
use crate::services::stats_service::StatsSnapshot;
use crate::services::text::plural;
use crate::theme::page_padding_rems;

use duplicates::duplicates_section;
use highlights::{highlights_and_sources_row, summary_cards_row};
use series::{
    GroupedLibraryInputs, LibraryFilterBarInputs, grouped_library_body, library_filter_bar,
};

pub(crate) use duplicates::DuplicatesView;

pub(crate) type RescanHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) type CancelScanHandler = RescanHandler;

fn scan_progress_line(progress: &ScanProgress) -> String {
    if progress.files_seen == 0 && progress.dirs_seen == 0 {
        return "Scanning library folders…".to_string();
    }
    let folder_noun = plural(progress.dirs_seen == 1, "folder", "folders");
    format!(
        "Scanning library folders… {} files seen in {} {folder_noun}.",
        progress.files_seen, progress.dirs_seen
    )
}

struct LibraryActionsInputs<'a> {
    directories: &'a [String],
    duplicates: &'a DuplicatesView<'a>,
    loading: bool,
    on_rescan: &'a RescanHandler,
    on_cancel_scan: &'a CancelScanHandler,
}

fn actions_row(inputs: &LibraryActionsInputs<'_>, cx: &mut App) -> impl IntoElement {
    let LibraryActionsInputs {
        directories,
        duplicates,
        loading,
        on_rescan,
        on_cancel_scan,
    } = inputs;
    let loading = *loading;
    let on_rescan = (*on_rescan).clone();
    let on_cancel_scan = (*on_cancel_scan).clone();
    let on_toggle_duplicate_view = duplicates.on_toggle_view.clone();
    h_flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(if directories.is_empty() {
                    "No library folders resolved. Set PLAYR_LIBRARY or place films in ~/Videos, ~/Movies or ~/Downloads.".to_string()
                } else {
                    format!("Folders: {}", directories.join(", "))
                }),
        )
        .child(
            Button::new("library-duplicates-toggle")
                .small()
                .label(if duplicates.showing {
                    "Library"
                } else {
                    "Duplicates"
                })
                .tooltip("List likely-duplicate and variant file groups (grouping only)")
                .on_click(move |_, window, cx| on_toggle_duplicate_view(window, cx)),
        )
        .child(
            Button::new("library-rescan")
                .small()
                .label(if loading { "Cancel" } else { "Rescan" })
                .on_click(move |_, window, cx| {
                    if loading {
                        on_cancel_scan(window, cx);
                    } else {
                        on_rescan(window, cx);
                    }
                }),
        )
}

pub(crate) struct LibraryRenderInputs<'a> {
    pub(crate) directories: &'a [String],
    pub(crate) items: &'a [MediaRef],
    pub(crate) state: &'a LoadState,
    pub(crate) scan_report: &'a ScanReport,
    pub(crate) scan_progress: &'a ScanProgress,
    pub(crate) filters: &'a CatalogFilters,
    pub(crate) watched_keys: &'a HashSet<String>,
    pub(crate) watched_episodes: &'a BTreeMap<String, BTreeSet<(u32, u32)>>,
    pub(crate) presets: &'a [FilterPreset],
    pub(crate) preset_name_input: &'a Entity<InputState>,
    pub(crate) on_set_filters: &'a SetFiltersHandler,
    pub(crate) on_save_preset: &'a SavePresetHandler,
    pub(crate) on_delete_preset: &'a DeletePresetHandler,
    pub(crate) columns: usize,
    pub(crate) viewport_width: f32,
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) collection_summaries: &'a [CollectionSummary],
    pub(crate) collection_new_name_input: &'a Entity<InputState>,
    pub(crate) on_collection: &'a CollectionActionHandler,
    pub(crate) on_open: OpenHandler,
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    pub(crate) on_rescan: RescanHandler,
    pub(crate) on_cancel_scan: CancelScanHandler,
    pub(crate) duplicates: &'a DuplicatesView<'a>,
    pub(crate) snapshot: &'a StatsSnapshot,
    pub(crate) history: &'a [HistoryItem],
    pub(crate) on_select: &'a SelectHandler,
}

fn library_header_sections(
    inputs: &LibraryRenderInputs<'_>,
    loading: bool,
    cx: &mut App,
) -> gpui_kit::Div {
    let padding_rems = page_padding_rems(inputs.viewport_width);
    let mut page = v_flex()
        .gap_4()
        .px(rems(padding_rems))
        .pt(rems(1.5))
        .pb(rems(1.5));
    page = page.child(heading_block(
        "YOUR MEDIA",
        "Local library",
        "Browse the titles you have played and the files you keep close.",
        cx,
    ));
    page = page.child(actions_row(
        &LibraryActionsInputs {
            directories: inputs.directories,
            duplicates: inputs.duplicates,
            loading,
            on_rescan: &inputs.on_rescan,
            on_cancel_scan: &inputs.on_cancel_scan,
        },
        cx,
    ));
    if let Some(line) = inputs.scan_report.summary_line() {
        page = page.child(
            div()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(line),
        );
    }
    let collections_section: AnyElement = collections_library_section(
        inputs.collection_summaries,
        inputs.collection_new_name_input,
        inputs.on_collection,
        cx,
    );
    page = page.child(collections_section);
    page = page.child(summary_cards_row(inputs.snapshot, cx));
    page = page.child(highlights_and_sources_row(
        inputs.items,
        inputs.history,
        &inputs.on_open,
        inputs.on_select,
        cx,
    ));
    page
}

pub(crate) fn render(inputs: &LibraryRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let loading = *inputs.state == LoadState::Loading;
    let mut page = library_header_sections(inputs, loading, cx);
    if loading && inputs.items.is_empty() {
        return page
            .child(loading_state("local library folders", cx))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(scan_progress_line(inputs.scan_progress)),
            );
    }
    if loading {
        page = page.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(scan_progress_line(inputs.scan_progress)),
        );
    }
    if inputs.items.is_empty() {
        return page.child(empty_state_with_icon(
            "No local movies found",
            "The folders above are scanned for video files by filename. Add films there, then choose Rescan.",
            IconName::FolderOpen,
            None,
            cx,
        ));
    }
    if inputs.duplicates.showing {
        return page.child(duplicates_section(inputs.duplicates, cx));
    }
    page = page.child(library_filter_bar(&LibraryFilterBarInputs {
        items: inputs.items,
        filters: inputs.filters,
        presets: inputs.presets,
        preset_name_input: inputs.preset_name_input,
        on_set_filters: inputs.on_set_filters,
        on_save_preset: inputs.on_save_preset,
        on_delete_preset: inputs.on_delete_preset,
    }));
    let visible = inputs
        .filters
        .apply_with_watched(inputs.items, inputs.watched_keys);
    if visible.is_empty() {
        return page.child(empty_state(
            "Nothing matches these filters",
            "Clear or loosen the filters above to see the rest of your local library.",
            cx,
        ));
    }
    page = page.children(grouped_library_body(
        &GroupedLibraryInputs {
            visible: &visible,
            watched_episodes: inputs.watched_episodes,
            columns: inputs.columns,
            watchlisted: inputs.watchlisted,
            on_open: &inputs.on_open,
            on_toggle_watchlist: &inputs.on_toggle_watchlist,
        },
        cx,
    ));
    page
}
