use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div, rems};

use crate::services::catalog_service::{
    AVAILABLE_ONLY_TOGGLE_NAME, CatalogFilters, KindFilter, LOCAL_ONLY_TOGGLE_NAME,
    MISSING_ARTWORK_TOGGLE_NAME, MISSING_METADATA_TOGGLE_NAME, WatchedStatus,
    cycle_genre_selection, genre_label, next_quality_floor, next_rating_preset, next_seed_preset,
    next_year_preset, quality_label, rating_label, sanitize_genres, seeds_label, watched_label,
    year_label,
};

use super::{AdvancedFiltersInputs, FilterChipSpec, filter_chip};

pub(super) fn group_label(text: &'static str, cx: &App) -> impl IntoElement {
    div()
        .text_size(rems(0.75))
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

fn filter_group(label: &'static str, chips: Vec<AnyElement>, cx: &App) -> AnyElement {
    v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(0.5))
        .child(group_label(label, cx))
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .gap(rems(0.5))
                .children(chips),
        )
        .into_any_element()
}

const fn kind_id(kind: KindFilter) -> &'static str {
    match kind {
        KindFilter::All => "explore-all",
        KindFilter::Movies => "explore-movies",
        KindFilter::Series => "explore-series",
    }
}

pub(super) fn kind_group(inputs: &AdvancedFiltersInputs<'_>, cx: &mut App) -> AnyElement {
    let mut chips = Vec::new();
    for kind in [KindFilter::All, KindFilter::Movies, KindFilter::Series] {
        let mut next = inputs.filters.clone();
        next.kind = kind;
        chips.push(
            filter_chip(
                FilterChipSpec {
                    id: kind_id(kind).to_string(),
                    label: kind.label().to_string(),
                    selected: inputs.filters.kind == kind,
                    next,
                },
                inputs.on_set_filters,
                cx,
            )
            .into_any_element(),
        );
    }
    filter_group("Kind", chips, cx)
}

pub(super) fn quality_group(inputs: &AdvancedFiltersInputs<'_>, cx: &mut App) -> AnyElement {
    let filters = inputs.filters;
    let mut quality_next = filters.clone();
    quality_next.min_quality = next_quality_floor(filters.min_quality);

    let mut year_next = filters.clone();
    next_year_preset(filters).apply_to(&mut year_next);

    let mut seeds_next = filters.clone();
    next_seed_preset(filters).apply_to(&mut seeds_next);

    filter_group(
        "Quality & year",
        vec![
            filter_chip(
                FilterChipSpec {
                    id: "explore-quality".to_string(),
                    label: quality_label(filters.min_quality),
                    selected: filters.min_quality.is_some(),
                    next: quality_next,
                },
                inputs.on_set_filters,
                cx,
            )
            .into_any_element(),
            filter_chip(
                FilterChipSpec {
                    id: "explore-year".to_string(),
                    label: year_label(filters),
                    selected: filters.year_from.is_some() || filters.year_to.is_some(),
                    next: year_next,
                },
                inputs.on_set_filters,
                cx,
            )
            .into_any_element(),
            filter_chip(
                FilterChipSpec {
                    id: "explore-seeds".to_string(),
                    label: seeds_label(filters),
                    selected: filters.min_seeds > 0,
                    next: seeds_next,
                },
                inputs.on_set_filters,
                cx,
            )
            .into_any_element(),
        ],
        cx,
    )
}

pub(super) fn status_group(inputs: &AdvancedFiltersInputs<'_>, cx: &mut App) -> AnyElement {
    let filters = inputs.filters;
    let mut chips = Vec::new();
    let selected_genres = sanitize_genres(&filters.genres);
    if !inputs.available_genres.is_empty() || !selected_genres.is_empty() {
        let next_genres = cycle_genre_selection(&filters.genres, inputs.available_genres);
        let mut next = filters.clone();
        next.genres = next_genres;
        chips.push(
            filter_chip(
                FilterChipSpec {
                    id: "explore-genre".to_string(),
                    label: genre_label(&filters.genres),
                    selected: !selected_genres.is_empty(),
                    next,
                },
                inputs.on_set_filters,
                cx,
            )
            .into_any_element(),
        );
    }
    let mut rating_next = filters.clone();
    next_rating_preset(filters).apply_to(&mut rating_next);
    chips.push(
        filter_chip(
            FilterChipSpec {
                id: "explore-rating".to_string(),
                label: rating_label(filters),
                selected: filters.min_rating.is_some(),
                next: rating_next,
            },
            inputs.on_set_filters,
            cx,
        )
        .into_any_element(),
    );
    let next_watched = filters.watched.next();
    let mut watched_next = filters.clone();
    watched_next.watched = next_watched;
    chips.push(
        filter_chip(
            FilterChipSpec {
                id: "explore-watched".to_string(),
                label: watched_label(filters.watched),
                selected: filters.watched != WatchedStatus::Any,
                next: watched_next,
            },
            inputs.on_set_filters,
            cx,
        )
        .into_any_element(),
    );
    filter_group("Genre & status", chips, cx)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FilterToggle {
    MissingMetadata,
    MissingArtwork,
    LocalOnly,
    AvailableOnly,
}

impl FilterToggle {
    pub(super) const ALL: [Self; 4] = [
        Self::MissingMetadata,
        Self::MissingArtwork,
        Self::LocalOnly,
        Self::AvailableOnly,
    ];

    pub(super) const fn id(self) -> &'static str {
        match self {
            Self::MissingMetadata => "explore-missing-metadata",
            Self::MissingArtwork => "explore-missing-artwork",
            Self::LocalOnly => "explore-local-only",
            Self::AvailableOnly => "explore-available-only",
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::MissingMetadata => MISSING_METADATA_TOGGLE_NAME,
            Self::MissingArtwork => MISSING_ARTWORK_TOGGLE_NAME,
            Self::LocalOnly => LOCAL_ONLY_TOGGLE_NAME,
            Self::AvailableOnly => AVAILABLE_ONLY_TOGGLE_NAME,
        }
    }

    pub(super) const fn is_on(self, filters: &CatalogFilters) -> bool {
        match self {
            Self::MissingMetadata => filters.missing_metadata_only,
            Self::MissingArtwork => filters.missing_artwork_only,
            Self::LocalOnly => filters.local_only,
            Self::AvailableOnly => filters.available_only,
        }
    }

    pub(super) const fn toggle(self, filters: &mut CatalogFilters) {
        match self {
            Self::MissingMetadata => filters.missing_metadata_only = !filters.missing_metadata_only,
            Self::MissingArtwork => filters.missing_artwork_only = !filters.missing_artwork_only,
            Self::LocalOnly => filters.local_only = !filters.local_only,
            Self::AvailableOnly => filters.available_only = !filters.available_only,
        }
    }
}

pub(super) fn toggle_spec(toggle: FilterToggle, filters: &CatalogFilters) -> FilterChipSpec {
    let mut next = filters.clone();
    toggle.toggle(&mut next);
    FilterChipSpec {
        id: toggle.id().to_string(),
        label: toggle.label().to_string(),
        selected: toggle.is_on(filters),
        next,
    }
}

pub(super) fn availability_group(inputs: &AdvancedFiltersInputs<'_>, cx: &mut App) -> AnyElement {
    let filters = inputs.filters;
    let specs = FilterToggle::ALL.map(|toggle| toggle_spec(toggle, filters));
    let mut rows = v_flex().w_full().min_w_0().gap(rems(0.5));
    let mut pending: Option<FilterChipSpec> = None;
    for spec in specs {
        if let Some(first) = pending.take() {
            rows = rows.child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(rems(0.5))
                    .flex_wrap()
                    .child(filter_chip(first, inputs.on_set_filters, cx))
                    .child(filter_chip(spec, inputs.on_set_filters, cx)),
            );
        } else {
            pending = Some(spec);
        }
    }
    if let Some(last) = pending {
        rows = rows.child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(rems(0.5))
                .flex_wrap()
                .child(filter_chip(last, inputs.on_set_filters, cx)),
        );
    }
    v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(0.5))
        .child(group_label("Show only", cx))
        .child(rows)
        .into_any_element()
}
