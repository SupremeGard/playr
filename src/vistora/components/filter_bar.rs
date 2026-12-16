//! Shared kind/quality/year/seeds/sort filter bar for Explore and
//! Search, over `catalog_service::CatalogFilters` (pure logic). Both
//! pages previously carried near-identical copies of this bar; the
//! only per-page differences are the element-id prefix and the
//! optional search-within text input.
//!
//! Element ids are `{prefix}-<suffix>` (`explore-all`, … /
//! `search-filter-all`, …) — the historical ids both pages shipped
//! with, preserved exactly so existing UI tests keep resolving. New
//! controls add `{prefix}-year`, `{prefix}-seeds` and (Explore only)
//! `{prefix}-query`, plus the issue-#61 criteria (`{prefix}-genre`,
//! `{prefix}-rating`, `{prefix}-watched`, `{prefix}-missing-metadata`,
//! `{prefix}-missing-artwork`, `{prefix}-local-only`,
//! `{prefix}-available-only`) and the preset row
//! (`{prefix}-preset-<n>`, `{prefix}-preset-delete-<n>`,
//! `{prefix}-preset-name`, `{prefix}-preset-save`) when the page opts
//! into presets via [`FilterBarExtras`].
//!
//! The search-within input is opt-in per page: Explore passes its
//! retained `InputState`, Search passes `None` because its query
//! already lives in the shell top bar and a second field would only
//! duplicate it. The shell owns the input entity and mirrors its text
//! into `CatalogFilters::query` (see `app.rs`).
//!
//! Genre is a cycle over the genres actually present in the page's
//! current items (`FilterBarExtras::available_genres`, computed by
//! the page with `catalog_service::available_genres`): the button is
//! omitted entirely when neither an available genre nor an existing
//! selection exists to cycle between, so it is never a dead control.
//! The presets row (save/apply/delete named filter sets) likewise
//! renders only where a page supplies a preset-name input.

use std::rc::Rc;

use gpui_kit::base::h_flex;
use gpui_kit::base::v_flex;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div};

use crate::vistora::services::catalog_service::{
    CatalogFilters, FilterPreset, KindFilter, RatingPreset, SeedPreset, SortOrder, WatchedStatus,
    YearPreset, cycle_genre_selection, sanitize_genres,
};

/// Filter-change callback (shell owns the `CatalogFilters` state).
pub(crate) type SetFiltersHandler = Rc<dyn Fn(CatalogFilters, &mut Window, &mut App)>;

/// Save-preset callback (shell persists the named snapshot; issue #61).
pub(crate) type SavePresetHandler = Rc<dyn Fn(String, CatalogFilters, &mut Window, &mut App)>;

/// Delete-preset callback (shell removes the named snapshot; issue #61).
pub(crate) type DeletePresetHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// Page-supplied extras for the bar (issue #61): the genres present in
/// the page's current items, the saved presets, and — only on pages
/// whose filter set is the persisted one (Explore/Library) — the
/// retained preset-name field plus save/delete callbacks. Search
/// passes empty presets and no input/handlers, so no preset row
/// renders there.
pub(crate) struct FilterBarExtras<'a> {
    /// Genres present in the page's current (unfiltered) items.
    pub available_genres: &'a [String],
    /// Saved filter presets, most recently saved first.
    pub presets: &'a [FilterPreset],
    /// Retained preset-name input (save row), when presets are offered.
    pub preset_name_input: Option<&'a Entity<InputState>>,
    /// Save callback for the preset row, when offered.
    pub on_save_preset: Option<&'a SavePresetHandler>,
    /// Delete callback for preset chips, when offered.
    pub on_delete_preset: Option<&'a DeletePresetHandler>,
}

/// Element id for one bar control: `{prefix}-{suffix}`.
fn button_id(prefix: &str, suffix: &str) -> String {
    format!("{prefix}-{suffix}")
}

const fn sort_label(sort: SortOrder) -> &'static str {
    match sort {
        SortOrder::Relevance => "Sort: Relevance",
        SortOrder::YearNewest => "Sort: Newest",
        SortOrder::QualityHighest => "Sort: Quality",
        SortOrder::SeedsHighest => "Sort: Seeds",
        SortOrder::TitleAsc => "Sort: Title",
    }
}

const fn next_sort(sort: SortOrder) -> SortOrder {
    match sort {
        SortOrder::Relevance => SortOrder::YearNewest,
        SortOrder::YearNewest => SortOrder::QualityHighest,
        SortOrder::QualityHighest => SortOrder::SeedsHighest,
        SortOrder::SeedsHighest => SortOrder::TitleAsc,
        SortOrder::TitleAsc => SortOrder::Relevance,
    }
}

fn kind_button(
    id: String,
    label: &'static str,
    kind: KindFilter,
    current: &CatalogFilters,
    on_set: &SetFiltersHandler,
) -> impl IntoElement {
    let mut next = current.clone();
    next.kind = kind;
    let handler = on_set.clone();
    let button = if current.kind == kind {
        Button::new(id).primary().small().label(label)
    } else {
        Button::new(id).small().label(label)
    };
    button.on_click(move |_, window, cx| handler(next.clone(), window, cx))
}

/// Cycle one field of a cloned filter set and dispatch it.
fn cycle_button(
    id: String,
    label: String,
    mut next: CatalogFilters,
    mutate: impl Fn(&mut CatalogFilters) + 'static,
    on_set: &SetFiltersHandler,
) -> impl IntoElement {
    mutate(&mut next);
    let handler = on_set.clone();
    Button::new(id)
        .ghost()
        .small()
        .label(label)
        .on_click(move |_, window, cx| handler(next.clone(), window, cx))
}

/// On/off toggle label for a boolean criterion (issue #61).
fn toggle_label(name: &str, on: bool) -> String {
    format!("{name}: {}", if on { "On" } else { "Off" })
}

/// The issue-#61 criteria row: genre cycle (only when there is a
/// genre to cycle to or away from), rating/watched cycles, and the
/// missing-metadata / missing-artwork / local-only / available-only
/// toggles — each dispatching a whole modified clone like the
/// first-row cycles.
fn criteria_row(
    prefix: &str,
    filters: &CatalogFilters,
    on_set_filters: &SetFiltersHandler,
    extras: &FilterBarExtras<'_>,
) -> impl IntoElement {
    let mut row = h_flex().gap_2();

    let selected_genres = sanitize_genres(&filters.genres);
    if !extras.available_genres.is_empty() || !selected_genres.is_empty() {
        let genre_label = match selected_genres.len() {
            0 => "Genre: Any".to_string(),
            1 => format!("Genre: {}", selected_genres[0]),
            count => format!("Genre: {count} selected"),
        };
        let next_genres = cycle_genre_selection(&filters.genres, extras.available_genres);
        row = row.child(cycle_button(
            button_id(prefix, "genre"),
            genre_label,
            filters.clone(),
            move |next| next.genres.clone_from(&next_genres),
            on_set_filters,
        ));
    }

    let rating_label = RatingPreset::from_filters(filters).map_or_else(
        || "Rating: Custom".to_string(),
        |preset| format!("Rating: {}", preset.label()),
    );
    let next_rating =
        RatingPreset::from_filters(filters).map_or(RatingPreset::Any, RatingPreset::next);
    row = row.child(cycle_button(
        button_id(prefix, "rating"),
        rating_label,
        filters.clone(),
        move |next| next_rating.apply_to(next),
        on_set_filters,
    ));

    let next_watched: WatchedStatus = filters.watched.next();
    row = row.child(cycle_button(
        button_id(prefix, "watched"),
        format!("Watched: {}", filters.watched.label()),
        filters.clone(),
        move |next| next.watched = next_watched,
        on_set_filters,
    ));

    let missing_metadata = filters.missing_metadata_only;
    row = row.child(cycle_button(
        button_id(prefix, "missing-metadata"),
        toggle_label("Missing metadata", missing_metadata),
        filters.clone(),
        move |next| next.missing_metadata_only = !missing_metadata,
        on_set_filters,
    ));

    let missing_artwork = filters.missing_artwork_only;
    row = row.child(cycle_button(
        button_id(prefix, "missing-artwork"),
        toggle_label("Missing artwork", missing_artwork),
        filters.clone(),
        move |next| next.missing_artwork_only = !missing_artwork,
        on_set_filters,
    ));

    let local_only = filters.local_only;
    row = row.child(cycle_button(
        button_id(prefix, "local-only"),
        toggle_label("Local only", local_only),
        filters.clone(),
        move |next| next.local_only = !local_only,
        on_set_filters,
    ));

    let available_only = filters.available_only;
    row = row.child(cycle_button(
        button_id(prefix, "available-only"),
        toggle_label("Available only", available_only),
        filters.clone(),
        move |next| next.available_only = !available_only,
        on_set_filters,
    ));

    row
}

/// The saved-presets row (issue #61): one apply chip per preset (plus
/// a delete button when the page offers deletion) and, when a
/// preset-name input + save handler are supplied, the save controls
/// snapshotting the page's current filters under the typed name.
fn presets_row(
    prefix: &str,
    filters: &CatalogFilters,
    on_set_filters: &SetFiltersHandler,
    extras: &FilterBarExtras<'_>,
) -> impl IntoElement {
    let mut row = h_flex().gap_2();
    for (index, preset) in extras.presets.iter().enumerate() {
        let handler = on_set_filters.clone();
        let preset_filters = preset.filters.clone();
        row = row.child(
            Button::new(button_id(prefix, &format!("preset-{index}")))
                .small()
                .label(preset.name.clone())
                .on_click(move |_, window, cx| handler(preset_filters.clone(), window, cx)),
        );
        if let Some(on_delete) = extras.on_delete_preset {
            let handler = on_delete.clone();
            let name = preset.name.clone();
            row = row.child(
                Button::new(button_id(prefix, &format!("preset-delete-{index}")))
                    .ghost()
                    .small()
                    .label("×")
                    .accessibility_label(format!("Delete preset {}", preset.name))
                    .tooltip(format!("Delete preset {}", preset.name))
                    .on_click(move |_, window, cx| handler(&name, window, cx)),
            );
        }
    }
    if let (Some(input), Some(on_save)) = (extras.preset_name_input, extras.on_save_preset) {
        let handler = on_save.clone();
        let input = input.clone();
        let current = filters.clone();
        row = row
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&input).id(button_id(prefix, "preset-name"))),
            )
            .child(
                Button::new(button_id(prefix, "preset-save"))
                    .ghost()
                    .small()
                    .label("Save preset")
                    .on_click(move |_, window, cx| {
                        let name = input.read(cx).value().to_string();
                        handler(name, current.clone(), window, cx);
                    }),
            );
    }
    row
}

/// Kind/quality/year/seeds/sort/clear controls reflecting the active
/// filters, the issue-#61 criteria row, the saved-presets row (when
/// the page offers presets), plus the optional search-within input
/// row. Each button dispatches a whole modified [`CatalogFilters`]
/// clone.
pub(crate) fn filter_bar(
    filters: &CatalogFilters,
    on_set_filters: &SetFiltersHandler,
    prefix: &str,
    query_input: Option<&Entity<InputState>>,
    extras: &FilterBarExtras<'_>,
) -> impl IntoElement {
    let quality_label = filters.min_quality.map_or_else(
        || "Quality: Any".to_string(),
        |quality| format!("Quality: {quality}p+"),
    );
    let next_quality = match filters.min_quality {
        None => Some(720),
        Some(720) => Some(1080),
        _ => None,
    };
    let year_label = YearPreset::from_filters(filters).map_or_else(
        || "Year: Custom".to_string(),
        |preset| format!("Year: {}", preset.label()),
    );
    // Custom bounds (no preset owns them) restart the cycle at Any.
    let next_year = YearPreset::from_filters(filters).map_or(YearPreset::Any, YearPreset::next);
    let seeds_label = SeedPreset::from_filters(filters).map_or_else(
        || "Seeds: Custom".to_string(),
        |preset| format!("Seeds: {}", preset.label()),
    );
    let next_seeds = SeedPreset::from_filters(filters).map_or(SeedPreset::Any, SeedPreset::next);
    let next_sort_value = next_sort(filters.sort);
    let clear_handler = on_set_filters.clone();

    let mut bar = v_flex()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .child(kind_button(
                    button_id(prefix, "all"),
                    "All",
                    KindFilter::All,
                    filters,
                    on_set_filters,
                ))
                .child(kind_button(
                    button_id(prefix, "movies"),
                    "Movies",
                    KindFilter::Movies,
                    filters,
                    on_set_filters,
                ))
                .child(kind_button(
                    button_id(prefix, "series"),
                    "TV Series",
                    KindFilter::Series,
                    filters,
                    on_set_filters,
                ))
                .child(cycle_button(
                    button_id(prefix, "quality"),
                    quality_label,
                    filters.clone(),
                    move |next| next.min_quality = next_quality,
                    on_set_filters,
                ))
                .child(cycle_button(
                    button_id(prefix, "year"),
                    year_label,
                    filters.clone(),
                    move |next| next_year.apply_to(next),
                    on_set_filters,
                ))
                .child(cycle_button(
                    button_id(prefix, "seeds"),
                    seeds_label,
                    filters.clone(),
                    move |next| next_seeds.apply_to(next),
                    on_set_filters,
                ))
                .child(cycle_button(
                    button_id(prefix, "sort"),
                    sort_label(filters.sort).to_string(),
                    filters.clone(),
                    move |next| next.sort = next_sort_value,
                    on_set_filters,
                ))
                .child(
                    Button::new(button_id(prefix, "clear"))
                        .ghost()
                        .small()
                        .label("Clear filters")
                        .on_click(move |_, window, cx| {
                            clear_handler(CatalogFilters::default(), window, cx);
                        }),
                ),
        )
        .child(criteria_row(prefix, filters, on_set_filters, extras));
    if !extras.presets.is_empty() || extras.preset_name_input.is_some() {
        bar = bar.child(presets_row(prefix, filters, on_set_filters, extras));
    }
    if let Some(input) = query_input {
        bar = bar.child(
            div().flex_1().min_w_0().child(
                Input::new(input)
                    .id(button_id(prefix, "query"))
                    .cleanable(true),
            ),
        );
    }
    bar
}

#[cfg(test)]
mod tests {
    use super::button_id;

    /// Regression guard: the shared bar must keep emitting the exact
    /// element ids both pages shipped before dedup (UI tests resolve
    /// against these), plus the new controls' ids.
    #[test]
    fn element_ids_match_historical_page_ids() {
        for suffix in ["all", "movies", "series", "quality", "sort", "clear"] {
            assert_eq!(button_id("explore", suffix), format!("explore-{suffix}"));
            assert_eq!(
                button_id("search-filter", suffix),
                format!("search-filter-{suffix}")
            );
        }
        assert_eq!(button_id("explore", "year"), "explore-year");
        assert_eq!(button_id("explore", "seeds"), "explore-seeds");
        assert_eq!(button_id("explore", "query"), "explore-query");
        assert_eq!(button_id("search-filter", "year"), "search-filter-year");
        assert_eq!(button_id("search-filter", "seeds"), "search-filter-seeds");
        // Issue #61 criteria + preset controls, on each prefix.
        for suffix in [
            "genre",
            "rating",
            "watched",
            "missing-metadata",
            "missing-artwork",
            "local-only",
            "available-only",
            "preset-name",
            "preset-save",
        ] {
            assert_eq!(button_id("explore", suffix), format!("explore-{suffix}"));
            assert_eq!(button_id("library", suffix), format!("library-{suffix}"));
        }
        assert_eq!(button_id("explore", "preset-0"), "explore-preset-0");
        assert_eq!(
            button_id("library", "preset-delete-0"),
            "library-preset-delete-0"
        );
    }
}
