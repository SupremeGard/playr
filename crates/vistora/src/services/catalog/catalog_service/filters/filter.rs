use std::collections::HashSet;

use serde_json::{Value, json};

use super::super::super::super::{MediaRef, decode_string_array};
use super::super::genres::sanitize_genres;
use super::super::watched::{
    media_is_missing_artwork, media_is_missing_metadata, media_is_watched,
};
use super::enums::{KindFilter, SortOrder, WatchedStatus};
use super::sanitize_min_rating;

#[derive(Debug, Clone, PartialEq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent filter toggles (missing-metadata/artwork, local-only, available-only)"
)]
pub(crate) struct CatalogFilters {
    pub kind: KindFilter,
    pub year_from: Option<i64>,
    pub year_to: Option<i64>,
    pub min_quality: Option<u32>,
    pub min_seeds: i64,
    pub query: String,
    pub sort: SortOrder,
    pub genres: Vec<String>,
    pub min_rating: Option<f64>,
    pub watched: WatchedStatus,
    pub missing_metadata_only: bool,
    pub missing_artwork_only: bool,
    pub local_only: bool,
    pub available_only: bool,
}

struct FilterMatchInputs<'a> {
    needle: &'a str,
    selected_genres: &'a [String],
    min_rating: Option<f64>,
    watched_keys: &'a HashSet<String>,
}

impl CatalogFilters {
    #[must_use]
    pub fn normalized(&self) -> Self {
        Self {
            genres: sanitize_genres(&self.genres),
            min_rating: sanitize_min_rating(self.min_rating),
            min_seeds: self.min_seeds.max(0),
            kind: self.kind,
            year_from: self.year_from,
            year_to: self.year_to,
            min_quality: self.min_quality,
            query: self.query.clone(),
            sort: self.sort,
            watched: self.watched,
            missing_metadata_only: self.missing_metadata_only,
            missing_artwork_only: self.missing_artwork_only,
            local_only: self.local_only,
            available_only: self.available_only,
        }
    }

    #[must_use]
    pub fn to_json_value(&self) -> Value {
        let this = self.normalized();
        json!({
            "kind": match this.kind {
                KindFilter::All => "all",
                KindFilter::Movies => "movies",
                KindFilter::Series => "series",
            },
            "year_from": this.year_from,
            "year_to": this.year_to,
            "min_quality": this.min_quality,
            "min_seeds": this.min_seeds,
            "min_rating": this.min_rating,
            "genres": this.genres,
            "watched": this.watched.as_str(),
            "missing_metadata_only": this.missing_metadata_only,
            "missing_artwork_only": this.missing_artwork_only,
            "local_only": this.local_only,
            "available_only": this.available_only,
            "query": this.query,
            "sort": match this.sort {
                SortOrder::Relevance => "relevance",
                SortOrder::YearNewest => "year_newest",
                SortOrder::QualityHighest => "quality_highest",
                SortOrder::SeedsHighest => "seeds_highest",
                SortOrder::TitleAsc => "title_asc",
            },
        })
    }

    #[must_use]
    pub fn from_json_value(value: &Value) -> Self {
        let Some(object) = value.as_object() else {
            return Self::default();
        };
        let string = |key: &str| object.get(key).and_then(Value::as_str);
        let kind = match string("kind")
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("movies") => KindFilter::Movies,
            Some("series") => KindFilter::Series,
            _ => KindFilter::All,
        };
        let sort = match string("sort")
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("year_newest") => SortOrder::YearNewest,
            Some("quality_highest") => SortOrder::QualityHighest,
            Some("seeds_highest") => SortOrder::SeedsHighest,
            Some("title_asc") => SortOrder::TitleAsc,
            _ => SortOrder::Relevance,
        };
        let genres: Vec<String> = object
            .get("genres")
            .and_then(decode_string_array)
            .unwrap_or_default();
        Self {
            kind,
            year_from: object.get("year_from").and_then(Value::as_i64),
            year_to: object.get("year_to").and_then(Value::as_i64),
            min_quality: object
                .get("min_quality")
                .and_then(Value::as_u64)
                .and_then(|quality| u32::try_from(quality).ok()),
            min_seeds: object.get("min_seeds").and_then(Value::as_i64).unwrap_or(0),
            min_rating: object.get("min_rating").and_then(Value::as_f64),
            genres,
            watched: string("watched")
                .and_then(WatchedStatus::parse)
                .unwrap_or_default(),
            missing_metadata_only: object
                .get("missing_metadata_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            missing_artwork_only: object
                .get("missing_artwork_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            local_only: object
                .get("local_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            available_only: object
                .get("available_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            query: string("query").map_or_default(ToString::to_string),
            sort,
        }
        .normalized()
    }

    #[must_use]
    #[cfg(test)]
    pub fn apply(&self, items: &[MediaRef]) -> Vec<MediaRef> {
        self.apply_with_watched(items, &HashSet::new())
    }

    #[must_use]
    pub fn apply_with_watched(
        &self,
        items: &[MediaRef],
        watched_keys: &HashSet<String>,
    ) -> Vec<MediaRef> {
        let needle = self.query.trim().to_lowercase();
        let selected_genres: Vec<String> = sanitize_genres(&self.genres)
            .iter()
            .map(|genre| genre.to_lowercase())
            .collect();
        let min_rating = sanitize_min_rating(self.min_rating);
        let match_inputs = FilterMatchInputs {
            needle: &needle,
            selected_genres: &selected_genres,
            min_rating,
            watched_keys,
        };
        let mut filtered: Vec<MediaRef> = items
            .iter()
            .filter(|media| self.includes(media, &match_inputs))
            .cloned()
            .collect();
        match self.sort {
            SortOrder::Relevance => {}
            SortOrder::YearNewest => {
                filtered.sort_by_key(|media| std::cmp::Reverse(media.year));
            }
            SortOrder::QualityHighest => {
                filtered.sort_by_key(|media| std::cmp::Reverse(media.quality));
            }
            SortOrder::SeedsHighest => {
                filtered.sort_by_key(|media| std::cmp::Reverse(media.seeds));
            }
            SortOrder::TitleAsc => {
                filtered.sort_by_cached_key(|media| media.title.to_lowercase());
            }
        }
        filtered
    }

    #[must_use]
    pub fn active_filter_count(&self) -> usize {
        let mut count = 0;
        if !matches!(self.kind, KindFilter::All) {
            count += 1;
        }
        if self.year_from.is_some() {
            count += 1;
        }
        if self.year_to.is_some() {
            count += 1;
        }
        if self.min_quality.is_some() {
            count += 1;
        }
        if self.min_seeds > 0 {
            count += 1;
        }
        if !self.query.trim().is_empty() {
            count += 1;
        }
        if !sanitize_genres(&self.genres).is_empty() {
            count += 1;
        }
        if sanitize_min_rating(self.min_rating).is_some() {
            count += 1;
        }
        if !matches!(self.watched, WatchedStatus::Any) {
            count += 1;
        }
        if self.missing_metadata_only {
            count += 1;
        }
        if self.missing_artwork_only {
            count += 1;
        }
        if self.local_only {
            count += 1;
        }
        if self.available_only {
            count += 1;
        }
        count
    }

    fn includes(&self, media: &MediaRef, match_inputs: &FilterMatchInputs<'_>) -> bool {
        let needle = match_inputs.needle;
        let selected_genres = match_inputs.selected_genres;
        let min_rating = match_inputs.min_rating;
        let watched_keys = match_inputs.watched_keys;
        if !needle.is_empty() && !media.title.to_lowercase().contains(needle) {
            return false;
        }
        if !self.kind.allows(media) {
            return false;
        }
        if self.year_from.is_some() || self.year_to.is_some() {
            let Some(year) = media.year else {
                return false;
            };
            if self.year_from.is_some_and(|from| year < from) {
                return false;
            }
            if self.year_to.is_some_and(|to| year > to) {
                return false;
            }
        }
        if let Some(min_quality) = self.min_quality
            && media.quality.is_none_or(|quality| quality < min_quality)
        {
            return false;
        }
        if media.seeds < self.min_seeds {
            return false;
        }
        if !selected_genres.is_empty()
            && !media.genres.iter().any(|genre| {
                selected_genres
                    .iter()
                    .any(|w| w == &genre.trim().to_lowercase())
            })
        {
            return false;
        }
        if let Some(floor) = min_rating
            && media
                .rating
                .is_none_or(|rating| !rating.is_finite() || rating < floor)
        {
            return false;
        }
        match self.watched {
            WatchedStatus::Any => {}
            WatchedStatus::Watched => {
                if !media_is_watched(media, watched_keys) {
                    return false;
                }
            }
            WatchedStatus::Unwatched => {
                if media_is_watched(media, watched_keys) {
                    return false;
                }
            }
        }
        if self.missing_metadata_only && !media_is_missing_metadata(media) {
            return false;
        }
        if self.missing_artwork_only && !media_is_missing_artwork(media) {
            return false;
        }
        if self.local_only && media.source_label.trim() != "Local Library" {
            return false;
        }
        if self.available_only && !media.available {
            return false;
        }
        true
    }
}
