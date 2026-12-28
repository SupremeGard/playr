use std::rc::Rc;

use gpui_kit::base::h_flex;
use gpui_kit::base::v_flex;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div};

use crate::services::catalog_service::{
    AVAILABLE_ONLY_TOGGLE_NAME, CLEAR_FILTERS_LABEL, CatalogFilters, FilterPreset, KindFilter,
    LOCAL_ONLY_TOGGLE_NAME, MISSING_ARTWORK_TOGGLE_NAME, MISSING_METADATA_TOGGLE_NAME,
    SAVE_PRESET_LABEL, cycle_genre_selection, delete_preset_label, genre_label, next_quality_floor,
    next_rating_preset, next_seed_preset, next_year_preset, quality_label, rating_label,
    sanitize_genres, seeds_label, sort_label, toggle_label, watched_label, year_label,
};

pub(crate) type SetFiltersHandler = Rc<dyn Fn(CatalogFilters, &mut Window, &mut App)>;

pub(crate) type SavePresetHandler = Rc<dyn Fn(String, CatalogFilters, &mut Window, &mut App)>;

pub(crate) type DeletePresetHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

pub(crate) struct FilterBarExtras<'a> {
    pub available_genres: &'a [String],
    pub presets: &'a [FilterPreset],
    pub preset_name_input: Option<&'a Entity<InputState>>,
    pub on_save_preset: Option<&'a SavePresetHandler>,
    pub on_delete_preset: Option<&'a DeletePresetHandler>,
}

fn button_id(prefix: &str, suffix: &str) -> String {
    format!("{prefix}-{suffix}")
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

fn criteria_row(
    prefix: &str,
    filters: &CatalogFilters,
    on_set_filters: &SetFiltersHandler,
    extras: &FilterBarExtras<'_>,
) -> impl IntoElement {
    let mut row = h_flex().gap_2();

    let selected_genres = sanitize_genres(&filters.genres);
    if !extras.available_genres.is_empty() || !selected_genres.is_empty() {
        let next_genres = cycle_genre_selection(&filters.genres, extras.available_genres);
        row = row.child(cycle_button(
            button_id(prefix, "genre"),
            genre_label(&filters.genres),
            filters.clone(),
            move |next| next.genres.clone_from(&next_genres),
            on_set_filters,
        ));
    }

    let next_rating = next_rating_preset(filters);
    row = row.child(cycle_button(
        button_id(prefix, "rating"),
        rating_label(filters),
        filters.clone(),
        move |next| next_rating.apply_to(next),
        on_set_filters,
    ));

    let next_watched = filters.watched.next();
    row = row.child(cycle_button(
        button_id(prefix, "watched"),
        watched_label(filters.watched),
        filters.clone(),
        move |next| next.watched = next_watched,
        on_set_filters,
    ));

    let missing_metadata = filters.missing_metadata_only;
    row = row.child(cycle_button(
        button_id(prefix, "missing-metadata"),
        toggle_label(MISSING_METADATA_TOGGLE_NAME, missing_metadata),
        filters.clone(),
        move |next| next.missing_metadata_only = !missing_metadata,
        on_set_filters,
    ));

    let missing_artwork = filters.missing_artwork_only;
    row = row.child(cycle_button(
        button_id(prefix, "missing-artwork"),
        toggle_label(MISSING_ARTWORK_TOGGLE_NAME, missing_artwork),
        filters.clone(),
        move |next| next.missing_artwork_only = !missing_artwork,
        on_set_filters,
    ));

    let local_only = filters.local_only;
    row = row.child(cycle_button(
        button_id(prefix, "local-only"),
        toggle_label(LOCAL_ONLY_TOGGLE_NAME, local_only),
        filters.clone(),
        move |next| next.local_only = !local_only,
        on_set_filters,
    ));

    let available_only = filters.available_only;
    row = row.child(cycle_button(
        button_id(prefix, "available-only"),
        toggle_label(AVAILABLE_ONLY_TOGGLE_NAME, available_only),
        filters.clone(),
        move |next| next.available_only = !available_only,
        on_set_filters,
    ));

    row
}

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
            let delete_label = delete_preset_label(&name);
            row = row.child(
                Button::new(button_id(prefix, &format!("preset-delete-{index}")))
                    .ghost()
                    .small()
                    .label("×")
                    .accessibility_label(delete_label.clone())
                    .tooltip(delete_label)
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
                    .label(SAVE_PRESET_LABEL)
                    .on_click(move |_, window, cx| {
                        let name = input.read(cx).value().to_string();
                        handler(name, current.clone(), window, cx);
                    }),
            );
    }
    row
}

fn primary_controls_row(
    prefix: &str,
    filters: &CatalogFilters,
    on_set_filters: &SetFiltersHandler,
) -> impl IntoElement {
    let next_quality = next_quality_floor(filters.min_quality);
    let next_year = next_year_preset(filters);
    let next_seeds = next_seed_preset(filters);
    let next_sort_value = filters.sort.next();
    let clear_handler = on_set_filters.clone();
    h_flex()
        .gap_2()
        .child(kind_button(
            button_id(prefix, "all"),
            KindFilter::All.label(),
            KindFilter::All,
            filters,
            on_set_filters,
        ))
        .child(kind_button(
            button_id(prefix, "movies"),
            KindFilter::Movies.label(),
            KindFilter::Movies,
            filters,
            on_set_filters,
        ))
        .child(kind_button(
            button_id(prefix, "series"),
            KindFilter::Series.label(),
            KindFilter::Series,
            filters,
            on_set_filters,
        ))
        .child(cycle_button(
            button_id(prefix, "quality"),
            quality_label(filters.min_quality),
            filters.clone(),
            move |next| next.min_quality = next_quality,
            on_set_filters,
        ))
        .child(cycle_button(
            button_id(prefix, "year"),
            year_label(filters),
            filters.clone(),
            move |next| next_year.apply_to(next),
            on_set_filters,
        ))
        .child(cycle_button(
            button_id(prefix, "seeds"),
            seeds_label(filters),
            filters.clone(),
            move |next| next_seeds.apply_to(next),
            on_set_filters,
        ))
        .child(cycle_button(
            button_id(prefix, "sort"),
            sort_label(None, filters.sort),
            filters.clone(),
            move |next| next.sort = next_sort_value,
            on_set_filters,
        ))
        .child(
            Button::new(button_id(prefix, "clear"))
                .ghost()
                .small()
                .label(CLEAR_FILTERS_LABEL)
                .on_click(move |_, window, cx| {
                    clear_handler(CatalogFilters::default(), window, cx);
                }),
        )
}

pub(crate) fn filter_bar(
    filters: &CatalogFilters,
    on_set_filters: &SetFiltersHandler,
    prefix: &str,
    query_input: Option<&Entity<InputState>>,
    extras: &FilterBarExtras<'_>,
) -> impl IntoElement {
    let mut bar = v_flex()
        .gap_2()
        .child(primary_controls_row(prefix, filters, on_set_filters))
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
