//! Local Library page: configured folders and the films found in them.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, Window,
};

use super::collection::{collections_library_section, CollectionActionHandler, CollectionSummary};
use super::settings::format_bytes;
use crate::vistora::components::filter_bar::{
    filter_bar, DeletePresetHandler, FilterBarExtras, SavePresetHandler, SetFiltersHandler,
};
use crate::vistora::components::poster_card::{poster_card, OpenHandler, WatchlistHandler};
use crate::vistora::components::states::{empty_state, loading_state};
use crate::vistora::pages::history::LoadState;
use crate::vistora::services::catalog_service::{available_genres, CatalogFilters, FilterPreset};
use crate::vistora::services::{
    episode_service::season_label,
    library_service::{
        duplicate_summary, group_local_library, DuplicateGroup, DuplicateHashState,
        DuplicateMember, HashProgress, LocalLibraryEntry, LocalSeriesGroup, ScanProgress,
        ScanReport,
    },
    MediaRef,
};

/// Rescan callback (shell owns the library scan; the page only asks).
pub type RescanHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Cancel-scan callback (same shape; the shell owns the token).
pub type CancelScanHandler = RescanHandler;

/// One honest progress line for a running scan (issue #60): running
/// counts only — a total/percentage would be invented, since the tree
/// size is what the walk is discovering. Pure.
fn scan_progress_line(progress: &ScanProgress) -> String {
    if progress.files_seen == 0 && progress.dirs_seen == 0 {
        return "Scanning library folders…".to_string();
    }
    let folder_noun = if progress.dirs_seen == 1 {
        "folder"
    } else {
        "folders"
    };
    format!(
        "Scanning library folders… {} files seen in {} {folder_noun}.",
        progress.files_seen, progress.dirs_seen
    )
}

/// Everything the Duplicates view (issue #62) renders, bundled so the
/// page signature stays readable. All state and async work (grouping
/// inputs, hashing jobs) are owned by the shell; this page is
/// presentational only and offers NO delete/move/file actions —
/// grouping is for manual cleanup outside the app.
pub struct DuplicatesView<'a> {
    /// Whether the Duplicates view replaces the poster grid.
    pub showing: bool,
    /// Current duplicate groups over the local library.
    pub groups: &'a [DuplicateGroup],
    /// The persisted hashing opt-in (`UserSettings::hash_duplicates`).
    pub hash_enabled: bool,
    /// Whether a hashing job is running.
    pub hash_running: bool,
    /// Latest hashing progress (meaningful while `hash_running`).
    pub hash_progress: HashProgress,
    /// Latest hashing outcome/blocked line, when any.
    pub hash_message: Option<&'a str>,
    /// Toggle between the grid and the Duplicates view.
    pub on_toggle_view: RescanHandler,
    /// Flip the hashing opt-in (starting/cancelling the job in the shell).
    pub on_toggle_hashing: RescanHandler,
    /// Hash candidates when idle; cancel the job while it runs.
    pub on_hash_action: RescanHandler,
}

/// One honest progress line for a running hash job (issue #62):
/// files hashed so far out of the fixed candidate total. Pure.
fn hash_progress_line(progress: &HashProgress) -> String {
    format!(
        "Hashing duplicate candidates\u{2026} {} of {} files hashed.",
        progress.completed, progress.total
    )
}

/// Short display form of a SHA-256 hex digest (issue #62): the first
/// 12 hex characters; the page appends the ellipsis/match state.
fn short_hash(hash: &str) -> &str {
    hash.get(..12).unwrap_or(hash)
}

/// One member row's detail line (issue #62): path, size (or an honest
/// unknown), year/quality when known, and hash state. Pure.
fn member_detail_line(member: &DuplicateMember) -> String {
    let mut parts = vec![
        member.path().to_string(),
        member
            .size
            .map_or_else(|| "size unknown".to_string(), format_bytes),
    ];
    if let Some(year) = member.media.year {
        parts.push(year.to_string());
    }
    if let Some(quality) = member.media.quality {
        parts.push(format!("{quality}p"));
    }
    parts.push(match &member.hash_state {
        DuplicateHashState::NotHashed => "SHA-256 not hashed".to_string(),
        DuplicateHashState::Hashed(hash) => format!("SHA-256 {}\u{2026}", short_hash(hash)),
        DuplicateHashState::ExactMatch(hash) => {
            format!(
                "SHA-256 {}\u{2026} \u{b7} exact content match",
                short_hash(hash)
            )
        }
    });
    parts.join(" \u{b7} ")
}

/// One duplicate group card (issue #62): heading plus one row per
/// member file. Presentational; no actions on files are offered.
fn duplicate_group_section(group: &DuplicateGroup, cx: &mut App) -> impl IntoElement {
    let year_label = group
        .year
        .map_or_else(|| "year unknown".to_string(), |year| year.to_string());
    let mut section = v_flex()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(format!(
                    "{} ({year_label}) \u{b7} {} \u{b7} {}",
                    group.display_title,
                    group.kind_family.label(),
                    group.classification.label()
                )),
        );
    for member in &group.members {
        section = section.child(
            v_flex()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child(member.media.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(member_detail_line(member)),
                ),
        );
    }
    section
}

/// The Duplicates view body (issue #62): hashing controls, the
/// counts summary line, any hash progress/outcome message, then the
/// group cards — or an honest empty state. The catalog filter bar
/// does not narrow this view: it groups the whole local library the
/// shell already filtered for display.
fn duplicates_section(view: &DuplicatesView<'_>, cx: &mut App) -> impl IntoElement {
    let on_toggle_hashing = view.on_toggle_hashing.clone();
    let on_hash_action = view.on_hash_action.clone();
    let mut controls = h_flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_lg()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Duplicate candidates"),
        )
        .child(
            Button::new("library-duplicates-hash-toggle")
                .small()
                .label(if view.hash_enabled {
                    "Hashing: On"
                } else {
                    "Hashing: Off"
                })
                .tooltip("Opt in to background SHA-256 hashing of same-size duplicate candidates (never during playback)")
                .on_click(move |_, window, cx| on_toggle_hashing(window, cx)),
        );
    if view.hash_enabled {
        controls = controls.child(
            Button::new("library-duplicates-hash-action")
                .small()
                .label(if view.hash_running {
                    "Cancel hashing"
                } else {
                    "Hash candidates"
                })
                .on_click(move |_, window, cx| on_hash_action(window, cx)),
        );
    }

    let mut section = v_flex()
        .gap_3()
        .child(controls)
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(
                    "Grouping only, for manual cleanup: nothing here deletes, moves, or changes a file. Same title and year with the same size are likely duplicates; different sizes are variants.",
                ),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(duplicate_summary(view.groups).line()),
        );
    if view.hash_running {
        section = section.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(hash_progress_line(&view.hash_progress)),
        );
    }
    if let Some(message) = view.hash_message {
        section = section.child(
            div()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(message.to_string()),
        );
    }
    if !view.hash_enabled {
        section = section.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    "Content hashing is off. Turn Hashing on to verify same-size candidates by SHA-256 in the background (never during playback); results stay in memory for this session.",
                ),
        );
    }
    if view.groups.is_empty() {
        section = section.child(empty_state(
            "No duplicates found",
            "No two local files share a clean title, year, and kind. Rescan after adding or removing files.",
            cx,
        ));
    } else {
        for group in view.groups {
            section = section.child(duplicate_group_section(group, cx));
        }
    }
    section
}

/// Flat poster rows for single (ungrouped) refs (issue #63): the same
/// chunked grid the ungrouped Library always rendered.
fn single_rows(
    singles: &[&MediaRef],
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: &OpenHandler,
    on_toggle_watchlist: &WatchlistHandler,
) -> Vec<AnyElement> {
    singles
        .chunks(columns.max(1))
        .map(|chunk| {
            h_flex()
                .items_start()
                .gap_3()
                .children(chunk.iter().map(|media| {
                    poster_card(
                        (**media).clone(),
                        watchlisted(&media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    )
                    .into_any_element()
                }))
                .into_any_element()
        })
        .collect()
}

/// One grouped local series section (issue #63): series heading with
/// honest counts, then per-season headings (season `0` reads
/// "Specials" via `episode_service::season_label`, mirroring the
/// remote grouping) over poster rows in episode order; watched
/// episodes carry the card's Watched tag. Presentational only.
fn local_series_section(
    series: &LocalSeriesGroup,
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: &OpenHandler,
    on_toggle_watchlist: &WatchlistHandler,
    cx: &mut App,
) -> impl IntoElement {
    let episode_noun = if series.episode_count == 1 {
        "episode"
    } else {
        "episodes"
    };
    let mut section = v_flex()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(series.title.clone()),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "{} {episode_noun} \u{b7} {} watched",
                    series.episode_count, series.watched_count
                )),
        );
    for season in &series.seasons {
        section = section.child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(season_label(season.season)),
        );
        for chunk in season.episodes.chunks(columns.max(1)) {
            section = section.child(h_flex().items_start().gap_3().children(chunk.iter().map(
                |episode| {
                    poster_card(
                        episode.media.clone(),
                        watchlisted(&episode.media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    )
                    .with_watched(episode.watched)
                    .into_any_element()
                },
            )));
        }
    }
    section
}

/// Render the library page. Issue #61: the shared filter bar (the
/// shell's persisted Explore/Library filter set) narrows the local
/// grid — watched/missing/available/local criteria included — via
/// `CatalogFilters::apply_with_watched` over the local refs.
#[allow(clippy::too_many_arguments)]
#[allow(
    clippy::implicit_hasher,
    reason = "the shell passes the standard HashSet from completed_watched_keys"
)]
#[allow(
    clippy::too_many_lines,
    reason = "one render fn for the page; filter wiring (issue #61) should not force a split"
)]
pub fn render(
    directories: &[String],
    items: &[MediaRef],
    state: &LoadState,
    scan_report: &ScanReport,
    scan_progress: &ScanProgress,
    filters: &CatalogFilters,
    watched_keys: &HashSet<String>,
    watched_episodes: &BTreeMap<String, BTreeSet<(u32, u32)>>,
    presets: &[FilterPreset],
    preset_name_input: &Entity<InputState>,
    on_set_filters: &SetFiltersHandler,
    on_save_preset: &SavePresetHandler,
    on_delete_preset: &DeletePresetHandler,
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    collection_summaries: &[CollectionSummary],
    collection_new_name_input: &Entity<InputState>,
    on_collection: &CollectionActionHandler,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_rescan: RescanHandler,
    on_cancel_scan: CancelScanHandler,
    duplicates: &DuplicatesView<'_>,
    cx: &mut App,
) -> impl IntoElement {
    let loading = *state == LoadState::Loading;
    let on_toggle_duplicate_view = duplicates.on_toggle_view.clone();
    let mut page = v_flex().gap_4().p_6();
    page = page.child(
        h_flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xl()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child("Local Library"),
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
                    // Issue #60: while a scan runs the button becomes
                    // its cancel (cooperative; the walk polls the
                    // shell's token per entry). Idle it rescans.
                    .label(if loading { "Cancel" } else { "Rescan" })
                    .on_click(move |_, window, cx| {
                        if loading {
                            on_cancel_scan(window, cx);
                        } else {
                            on_rescan(window, cx);
                        }
                    }),
            ),
    );
    page = page.child(
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(if directories.is_empty() {
                "No library folders resolved. Set PLAYR_LIBRARY or place films in ~/Videos, ~/Movies or ~/Downloads.".to_string()
            } else {
                format!("Folders: {}", directories.join(", "))
            }),
    );
    // Scan gaps (missing/unreadable configured folders, depth-cap
    // hits) are stated on their own line, above the grid or the empty
    // state, so a folder problem never reads as an empty library.
    if let Some(line) = scan_report.summary_line() {
        page = page.child(
            div()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(line),
        );
    }
    // Issue #59: the Collections section rides above the scan-dependent
    // states below, so it stays reachable while scanning and when the
    // local scan found nothing.
    let collections_section: AnyElement = collections_library_section(
        collection_summaries,
        collection_new_name_input,
        on_collection,
        cx,
    );
    page = page.child(collections_section);
    // Scanning progress (issue #60): the walk reports running counts
    // (files seen / folders entered) which the shell mirrors into
    // `scan_progress`; the page states them verbatim and never
    // invents a total or percentage. On a rescan over an
    // already-loaded grid the existing posters stay visible under
    // this line until the scan lands (or is cancelled, keeping them).
    if loading && items.is_empty() {
        return page
            .child(loading_state("local library folders", cx))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(scan_progress_line(scan_progress)),
            );
    }
    if loading {
        page = page.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(scan_progress_line(scan_progress)),
        );
    }
    if items.is_empty() {
        return page.child(empty_state(
            "No local movies found",
            "The folders above are scanned for video files by filename. Add films there, then choose Rescan.",
            cx,
        ));
    }
    // Issue #62: the Duplicates view replaces the filter bar + grid
    // (it groups the whole display-filtered library; the header
    // toggle returns to the grid where filters apply).
    if duplicates.showing {
        return page.child(duplicates_section(duplicates, cx));
    }
    // Issue #61: filter controls over the local refs. The genre cycle
    // offers only genres the local items actually carry (NFO metadata
    // or filename-derived refs without any render no genre button).
    let genres = available_genres(items);
    let bar_extras = FilterBarExtras {
        available_genres: &genres,
        presets,
        preset_name_input: Some(preset_name_input),
        on_save_preset: Some(on_save_preset),
        on_delete_preset: Some(on_delete_preset),
    };
    page = page.child(filter_bar(
        filters,
        on_set_filters,
        "library",
        None,
        &bar_extras,
    ));
    let visible = filters.apply_with_watched(items, watched_keys);
    if visible.is_empty() {
        return page.child(empty_state(
            "Nothing matches these filters",
            "Clear or loosen the filters above to see the rest of your local library.",
            cx,
        ));
    }
    // Issue #63: series with at least two episode files group into
    // seasons → episodes sections (watched marks from history via
    // `watched_episodes`); everything else stays in the flat grid at
    // its original position. Grouping runs over the filtered refs, so
    // filters can shrink a series back to flat singles.
    let entries = group_local_library(&visible, watched_episodes);
    let mut singles: Vec<&MediaRef> = Vec::new();
    for entry in &entries {
        match entry {
            LocalLibraryEntry::Single(media) => singles.push(media),
            LocalLibraryEntry::Series(series) => {
                for row in single_rows(
                    &singles,
                    columns,
                    watchlisted,
                    &on_open,
                    &on_toggle_watchlist,
                ) {
                    page = page.child(row);
                }
                singles.clear();
                page = page.child(local_series_section(
                    series,
                    columns,
                    watchlisted,
                    &on_open,
                    &on_toggle_watchlist,
                    cx,
                ));
            }
        }
    }
    for row in single_rows(
        &singles,
        columns,
        watchlisted,
        &on_open,
        &on_toggle_watchlist,
    ) {
        page = page.child(row);
    }
    page
}
