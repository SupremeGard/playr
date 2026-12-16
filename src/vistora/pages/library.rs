//! Local Library page: configured folders and the films found in them.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, rems, AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _,
    StyledImage as _, Window,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use crate::vistora::components::collections::{
    collections_library_section, CollectionActionHandler, CollectionSummary,
};
use crate::vistora::components::filter_bar::{
    filter_bar, DeletePresetHandler, FilterBarExtras, SavePresetHandler, SetFiltersHandler,
};
use crate::vistora::components::poster_card::{poster_card, OpenHandler, WatchlistHandler};
use crate::vistora::components::sidebar::SelectHandler;
use crate::vistora::components::states::{
    empty_state, empty_state_with_icon, loading_state, LoadState,
};
use crate::vistora::navigation::Page;
use crate::vistora::services::catalog_service::{available_genres, CatalogFilters, FilterPreset};
use crate::vistora::services::history_service::{progress_fraction, HistoryItem};
use crate::vistora::services::stats_service::StatsSnapshot;
use crate::vistora::services::storage_service::format_bytes;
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
pub(crate) type RescanHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Cancel-scan callback (same shape; the shell owns the token).
pub(crate) type CancelScanHandler = RescanHandler;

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
pub(crate) struct DuplicatesView<'a> {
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

/// Page heading block (B7d frame): amber eyebrow, 30px title, muted
/// subtitle — frame strings passed verbatim by the caller.
fn heading_block(eyebrow: &str, title: &str, subtitle: &str, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child(eyebrow.to_string()),
        )
        .child(
            div()
                .text_size(rems(1.875))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(subtitle.to_string()),
        )
}

/// One frame stat card (B7d): caps label, large value, muted sub.
fn stat_card(label: &str, value: String, sub: String, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .flex_1()
        .min_w_0()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_size(rems(1.75))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(value),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(sub),
        )
}

/// "Across N tracked entry/entries" sublabel (1-entry singular).
fn tracked_entries_sub(tracked: usize) -> String {
    format!(
        "Across {tracked} tracked entr{}",
        if tracked == 1 { "y" } else { "ies" }
    )
}

/// Library highlights (B7d, B6 A23): local items present in history
/// (normalized-title match), ordered by tracked play count
/// descending with most-recent play as the tiebreak, capped at 2.
/// Each carries its best play count and its honest resume fraction
/// (most recent positioned matching row). Pure.
fn library_highlights(
    items: &[MediaRef],
    history: &[HistoryItem],
) -> Vec<(MediaRef, u32, Option<f32>)> {
    let mut scored: Vec<(MediaRef, u32, u64, Option<f32>)> = Vec::new();
    for media in items {
        let needle = crate::util::normalize(&media.title);
        if needle.is_empty() {
            continue;
        }
        let matching: Vec<&HistoryItem> = history
            .iter()
            .filter(|row| crate::util::normalize(&row.title) == needle)
            .collect();
        if matching.is_empty() {
            continue;
        }
        let play_count = matching.iter().map(|row| row.play_count).max().unwrap_or(0);
        let played_at = matching.iter().map(|row| row.played_at).max().unwrap_or(0);
        let progress = matching
            .iter()
            .filter(|row| row.position_secs.is_some())
            .max_by_key(|row| row.played_at)
            .and_then(|row| progress_fraction(row.position_secs, row.duration_secs));
        scored.push((media.clone(), play_count, played_at, progress));
    }
    scored.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| right.2.cmp(&left.2)));
    scored.truncate(2);
    scored
        .into_iter()
        .map(|(media, play_count, _, progress)| (media, play_count, progress))
        .collect()
}

/// One highlight card (B7d frame): artwork area (`rems(11.25)` high,
/// poster/backdrop covering or the typographic fallback), title,
/// and the honest meta (year/genres, then watched percent when a
/// resume fraction is known, else tracked plays). Click opens it.
fn highlight_card(
    media: MediaRef,
    play_count: u32,
    progress: Option<f32>,
    on_open: &OpenHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut meta = Vec::new();
    if let Some(year) = media.year {
        meta.push(year.to_string());
    }
    meta.extend(media.genres.iter().cloned());
    if let Some(fraction) = progress {
        meta.push(format!("{:.0}% watched", fraction.clamp(0.0, 1.0) * 100.0));
    } else if play_count > 0 {
        meta.push(format!(
            "{play_count} tracked play{}",
            if play_count == 1 { "" } else { "s" }
        ));
    }
    let artwork = media
        .poster_path
        .as_ref()
        .or(media.backdrop_path.as_ref())
        .map_or_else(
            || {
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui_kit::linear_gradient(
                        180.,
                        gpui_kit::linear_color_stop(cx.theme().sidebar, 0.),
                        gpui_kit::linear_color_stop(cx.theme().secondary, 1.),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_3()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_center()
                            .line_clamp(2)
                            .overflow_hidden()
                            .text_color(cx.theme().foreground)
                            .child(media.title.clone()),
                    )
                    .into_any_element()
            },
            |path| {
                gpui_kit::img(path.clone())
                    .absolute()
                    .inset_0()
                    .w_full()
                    .h_full()
                    .object_fit(gpui_kit::ObjectFit::Cover)
                    .into_any_element()
            },
        );
    let open = on_open.clone();
    let open_media = media.clone();
    v_flex()
        .id(format!("library-highlight-{}", media.id))
        .gap_2()
        .flex_1()
        .min_w_0()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .cursor_pointer()
        .on_click(move |_, window, cx| open(open_media.clone(), window, cx))
        .child(
            div()
                .relative()
                .w_full()
                .h(rems(11.25))
                .rounded_lg()
                .overflow_hidden()
                .bg(cx.theme().secondary)
                .child(artwork),
        )
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(media.title.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(meta.join(" · ")),
        )
}

/// "Local media" sources panel (B7d frame, B6 A23): MANAGE SOURCES
/// navigates to Settings (its Library-folders section).
fn sources_panel(on_select: &SelectHandler, cx: &mut App) -> impl IntoElement {
    let select = on_select.clone();
    v_flex()
        .gap_2()
        .flex_1()
        .min_w_0()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child("LIBRARY SOURCES"),
        )
        .child(
            div()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Local media"),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Manage your folders and refresh the titles available to Vistora."),
        )
        .child(
            h_flex().pt_2().child(
                Button::new("library-manage-sources")
                    .outline()
                    .small()
                    .label("MANAGE SOURCES")
                    .on_click(move |_, window, cx| select(Page::Settings, window, cx)),
            ),
        )
}

/// Render the library page. Issue #61: the shared filter bar (the
/// shell's persisted Explore/Library filter set) narrows the local
/// grid — watched/missing/available/local criteria included — via
/// `CatalogFilters::apply_with_watched` over the local refs.
#[allow(
    clippy::too_many_arguments,
    reason = "Library render's full DTO+handler set from the shell dispatch: directories/items/state/scan report+progress, persisted filter set with watched keys/episodes, presets+input, columns, collections, duplicates view, stats snapshot+history, and select/open/watchlist/collection/rescan handlers"
)]
#[allow(
    clippy::implicit_hasher,
    reason = "the shell passes the standard HashSet from completed_watched_keys"
)]
#[allow(
    clippy::too_many_lines,
    reason = "one render fn for the page; filter wiring (issue #61) should not force a split"
)]
pub(crate) fn render(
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
    snapshot: &StatsSnapshot,
    history: &[HistoryItem],
    on_select: &SelectHandler,
    cx: &mut App,
) -> impl IntoElement {
    let loading = *state == LoadState::Loading;
    let on_toggle_duplicate_view = duplicates.on_toggle_view.clone();
    let mut page = v_flex().gap_4().p_6();
    page = page.child(heading_block(
        "YOUR MEDIA",
        "Local library",
        "Browse the titles you have played and the files you keep close.",
        cx,
    ));
    // Actions row (B7d): folders line left (flex), Duplicates toggle
    // + Rescan/Cancel right — the frame draws no header buttons, so
    // the code features ride this row under the heading block.
    page = page.child(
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
    // B7d summary row: playback stat cards (shell snapshot) under
    // the collections section, above the scan-dependent states —
    // the same placement the collections section already takes, so
    // the loading return below keeps its semantics.
    page = page.child(
        h_flex()
            .items_stretch()
            .gap_4()
            .child(stat_card(
                "UNIQUE TITLES PLAYED",
                snapshot.unique_titles_played.to_string(),
                "From playback history".to_string(),
                cx,
            ))
            .child(stat_card(
                "TRACKED PLAYS",
                snapshot.total_plays_tracked.to_string(),
                tracked_entries_sub(snapshot.tracked_entries),
                cx,
            ))
            .child(stat_card(
                "OLDER ENTRIES",
                snapshot.untracked_entries.to_string(),
                "External or untracked".to_string(),
                cx,
            )),
    );
    // Highlights + sources row (B7d frame): up to two played-local
    // highlight cards beside the static sources panel.
    let mut highlights_row = h_flex().items_stretch().gap_4();
    for (media, play_count, progress) in library_highlights(items, history) {
        highlights_row =
            highlights_row.child(highlight_card(media, play_count, progress, &on_open, cx));
    }
    highlights_row = highlights_row.child(sources_panel(on_select, cx));
    page = page.child(highlights_row);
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
        return page.child(empty_state_with_icon(
            "No local movies found",
            "The folders above are scanned for video files by filename. Add films there, then choose Rescan.",
            IconName::FolderOpen,
            None,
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

#[cfg(test)]
mod tests {
    use super::library_highlights;
    use crate::vistora::services::history_service::HistoryItem;
    use crate::vistora::services::{MediaKind, MediaRef};

    fn media(title: &str) -> MediaRef {
        MediaRef {
            id: title.to_string(),
            title: title.to_string(),
            ..MediaRef::default()
        }
    }

    fn row(title: &str, play_count: u32, played_at: u64, duration: Option<u64>) -> HistoryItem {
        HistoryItem {
            title: title.to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            episode_label: None,
            position_secs: duration.map(|d| d / 2),
            played_at,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: duration,
            completed: None,
            watched_secs: 0,
            play_count,
        }
    }

    #[test]
    fn highlights_order_by_play_count_then_recency_and_cap_at_two() {
        let items = vec![
            media("Alpha"),
            media("Beta"),
            media("Gamma"),
            media("Unplayed"),
        ];
        let history = vec![
            row("Alpha", 1, 300, Some(600)),
            row("beta!", 5, 100, None),
            row("Gamma", 5, 200, Some(600)),
        ];
        let highlights = library_highlights(&items, &history);
        let titles: Vec<&str> = highlights
            .iter()
            .map(|(media, _, _)| media.title.as_str())
            .collect();
        // Beta/Gamma tie at 5 plays: Gamma is more recent. Cap 2
        // drops Alpha; the unplayed local title never qualifies.
        assert_eq!(titles, ["Gamma", "Beta"]);
        // Gamma's row carries position+duration: honest 50% fraction.
        assert_eq!(highlights[0].2, Some(0.5));
        assert_eq!(highlights[0].1, 5);
        // Beta's row knows no duration: no fraction, plays fallback.
        assert_eq!(highlights[1].2, None);
    }
}
