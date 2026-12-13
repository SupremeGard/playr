//! Pure catalog filtering and sorting over [`MediaRef`] lists.
//!
//! No I/O and no GPUI: given the items a page already holds and a
//! [`CatalogFilters`] value describing the user's current controls,
//! [`CatalogFilters::apply`] returns the filtered, sorted view. Pages own
//! the controls and the resulting ids; this module owns the semantics.
//!
//! Semantics worth knowing before wiring controls to it:
//!
//! - Kind comes primarily from [`MediaRef::kind`] ([`MediaKind`]),
//!   falling back to the legacy [`MediaRef::kind_label`] shim for refs
//!   built by older producers that only set the label. Semantics are
//!   preserved exactly: Movies accepts movie/local-video/external refs
//!   and the `movie` label; Series accepts series/season/episode refs
//!   and the `series` label; anything else is "unknown" and passes only
//!   [`KindFilter::All`]. Label matching trims whitespace and ignores
//!   ASCII case.
//! - A year bound excludes items whose year is unknown (`None`): once the
//!   user asks for e.g. "2000+", an item with no year cannot be shown to
//!   satisfy it. With no bounds set, unknown years pass.
//! - A quality floor likewise excludes items with unknown quality
//!   (`None`) when set; with no floor set they pass.
//! - Seeds are torrent-only data: archive (`Catalog`) and local-library
//!   hits carry `seeds == 0`, so any `min_seeds > 0` excludes them. That
//!   is intended (a seed floor is a torrent-swarm filter), but the UI
//!   should not offer it as a general "popularity" filter over mixed
//!   sources without saying so.
//! - Every sort is stable: items comparing equal keep their input
//!   (relevance/discovery) order. `Relevance` is the input order itself.

use super::{MediaKind, MediaRef};

/// Which kinds a page shows (matched on [`MediaRef::kind`], with the
/// legacy [`MediaRef::kind_label`] as fallback; see [`KindFilter::allows`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KindFilter {
    /// Every kind, including labels this build does not recognise.
    #[default]
    All,
    /// Only `movie` labels.
    Movies,
    /// Only `series` labels.
    Series,
}

impl KindFilter {
    /// Whether `media` passes this filter.
    ///
    /// Matched on the structured [`MediaRef::kind`] first, with the
    /// legacy [`MediaRef::kind_label`] as an equivalent fallback (trimmed,
    /// ASCII-case-insensitive `movie`/`series`) for refs older producers
    /// built with only the label. Outcome-preserved vs. the label-only
    /// implementation: Movies = [`MediaKind::Movie`] /
    /// [`MediaKind::LocalVideo`] / [`MediaKind::ExternalRef`] or a
    /// `movie` label; Series = [`MediaKind::Series`] /
    /// [`MediaKind::Season`] / [`MediaKind::Episode`] or a `series`
    /// label (episode/season refs were labelled `series` before the
    /// enum). Unknown kinds/labels (empty, `podcast`, …) pass only
    /// [`KindFilter::All`].
    #[must_use]
    pub fn allows(&self, media: &MediaRef) -> bool {
        let label = media.kind_label.trim();
        match self {
            KindFilter::All => true,
            KindFilter::Movies => {
                matches!(
                    media.kind,
                    MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef
                ) || label.eq_ignore_ascii_case("movie")
            }
            KindFilter::Series => {
                matches!(
                    media.kind,
                    MediaKind::Series | MediaKind::Season | MediaKind::Episode
                ) || label.eq_ignore_ascii_case("series")
            }
        }
    }
}

/// Order applied to the items that survive filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    /// Keep the input order (discovery/search relevance) untouched.
    #[default]
    Relevance,
    /// Newest release year first; unknown years last.
    YearNewest,
    /// Highest advertised quality first; unknown quality last.
    QualityHighest,
    /// Most seeds first.
    SeedsHighest,
    /// Title A–Z, case-insensitive.
    TitleAsc,
}

/// The filter and sort state behind the Explore (and search-result)
/// controls. All fields are plain values so a page can hold one of these,
/// mutate a field per control event, and re-`apply` on every render.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CatalogFilters {
    /// Kind restriction; [`KindFilter::All`] by default.
    pub kind: KindFilter,
    /// Inclusive lower year bound. Excludes items with unknown year.
    pub year_from: Option<i64>,
    /// Inclusive upper year bound. Excludes items with unknown year.
    pub year_to: Option<i64>,
    /// Minimum advertised height in pixels. Excludes unknown quality.
    pub min_quality: Option<u32>,
    /// Seed floor (`media.seeds >= min_seeds`). `0` (the default) keeps
    /// everything, including archive and local hits, which carry no seed
    /// count and therefore sit at `0`; any positive value excludes them.
    pub min_seeds: i64,
    /// Ordering of the surviving items.
    pub sort: SortOrder,
}

impl CatalogFilters {
    /// The items passing every filter, in `sort` order.
    ///
    /// Pure: `items` is never mutated. All sorts are stable, so ties keep
    /// their input order (`Vec::sort_by` / `sort_by_cached_key` are stable
    /// sorts); [`SortOrder::Relevance`] therefore preserves the input
    /// order exactly, filtered or not.
    #[must_use]
    pub fn apply(&self, items: &[MediaRef]) -> Vec<MediaRef> {
        let mut filtered: Vec<MediaRef> = items
            .iter()
            .filter(|media| self.includes(media))
            .cloned()
            .collect();
        match self.sort {
            SortOrder::Relevance => {}
            // `Option` orders `None` below every `Some`, so the reversed
            // comparison puts unknown years/qualities last for free.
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

    /// How many filters are currently restricting the list, for a UI
    /// badge: a non-`All` kind, each set year bound, a set quality floor,
    /// and a positive seed floor each count one. The sort order is a
    /// presentation choice, not a restriction, and never counts.
    #[must_use]
    pub const fn active_filter_count(&self) -> usize {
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
        count
    }

    /// Whether `media` survives every filter (sort order not consulted).
    fn includes(&self, media: &MediaRef) -> bool {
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
        if let Some(min_quality) = self.min_quality {
            if media.quality.is_none_or(|quality| quality < min_quality) {
                return false;
            }
        }
        media.seeds >= self.min_seeds
    }
}

#[cfg(test)]
mod tests {
    use super::{CatalogFilters, KindFilter, SortOrder};
    use crate::vistora::services::MediaRef;

    /// One item with the given identity-bearing fields; the rest is filler
    /// the filters never look at.
    fn media(
        id: &str,
        title: &str,
        year: Option<i64>,
        kind: &str,
        quality: Option<u32>,
        seeds: i64,
    ) -> MediaRef {
        MediaRef {
            id: id.to_string(),
            title: title.to_string(),
            year,
            kind_label: kind.to_string(),
            source_label: "Catalog".to_string(),
            quality,
            seeds,
            episode_label: None,
            play_target: None,
            poster_path: None,
            backdrop_path: None,
            overview: String::new(),
            rating: None,
            genres: Vec::new(),
            cast: Vec::new(),
            // `kind` = Generic and `external_ids` = default, so these
            // fixtures exercise the legacy-label fallback in `allows`.
            ..MediaRef::default()
        }
    }

    fn ids(items: &[MediaRef]) -> Vec<&str> {
        items.iter().map(|item| item.id.as_str()).collect()
    }

    /// A small mixed shelf, in a deliberate (non-sorted) input order.
    fn shelf() -> Vec<MediaRef> {
        vec![
            media("a", "Bravo", Some(2001), "movie", Some(720), 10),
            media("b", "alpha", Some(2020), "series", Some(1080), 50),
            media("c", "Charlie", None, "movie", None, 0),
            media("d", "delta", Some(1999), "series", Some(480), 5),
            media("e", "Echo", Some(2020), "podcast", Some(1080), 50),
        ]
    }

    #[test]
    fn default_filters_are_all_none_zero_relevance() {
        let filters = CatalogFilters::default();
        assert_eq!(filters.kind, KindFilter::All);
        assert_eq!(filters.year_from, None);
        assert_eq!(filters.year_to, None);
        assert_eq!(filters.min_quality, None);
        assert_eq!(filters.min_seeds, 0);
        assert_eq!(filters.sort, SortOrder::Relevance);
    }

    #[test]
    fn default_apply_is_a_noop_preserving_order_and_items() {
        let items = shelf();
        assert_eq!(CatalogFilters::default().apply(&items), items);
    }

    #[test]
    fn apply_on_empty_input_is_empty() {
        let filters = CatalogFilters {
            sort: SortOrder::TitleAsc,
            ..CatalogFilters::default()
        };
        assert_eq!(filters.apply(&[]).len(), 0);
    }

    #[test]
    fn kind_all_allows_every_label_including_unknown_and_empty() {
        for label in ["movie", "series", "podcast", ""] {
            let item = media("x", "X", None, label, None, 0);
            assert!(KindFilter::All.allows(&item), "All must allow {label:?}");
        }
    }

    #[test]
    fn kind_movies_allows_only_movies() {
        let movie = media("m", "M", None, "movie", None, 0);
        let series = media("s", "S", None, "series", None, 0);
        let unknown = media("u", "U", None, "podcast", None, 0);
        assert!(KindFilter::Movies.allows(&movie));
        assert!(!KindFilter::Movies.allows(&series));
        assert!(!KindFilter::Movies.allows(&unknown));
    }

    #[test]
    fn kind_series_allows_only_series() {
        let movie = media("m", "M", None, "movie", None, 0);
        let series = media("s", "S", None, "series", None, 0);
        let unknown = media("u", "U", None, "", None, 0);
        assert!(KindFilter::Series.allows(&series));
        assert!(!KindFilter::Series.allows(&movie));
        assert!(!KindFilter::Series.allows(&unknown));
    }

    #[test]
    fn kind_matching_trims_and_ignores_ascii_case() {
        let loud_movie = media("m", "M", None, " MOVIE ", None, 0);
        let mixed_series = media("s", "S", None, "Series", None, 0);
        assert!(KindFilter::Movies.allows(&loud_movie));
        assert!(KindFilter::Series.allows(&mixed_series));
    }

    #[test]
    fn kind_filter_matches_on_media_kind_preserving_current_semantics() {
        use crate::vistora::services::MediaKind;

        fn with_kind(kind: MediaKind) -> MediaRef {
            MediaRef {
                kind,
                ..media("k", "K", None, "", None, 0)
            }
        }

        // Empty legacy label: the decision is purely the enum's.
        assert!(KindFilter::Movies.allows(&with_kind(MediaKind::Movie)));
        assert!(KindFilter::Movies.allows(&with_kind(MediaKind::LocalVideo)));
        assert!(KindFilter::Movies.allows(&with_kind(MediaKind::ExternalRef)));
        assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Series)));
        assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Season)));
        assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Episode)));
        assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::LocalAudio)));
        assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Generic)));

        // Episode/season hits were labelled `series` before this change,
        // so the Series filter must keep accepting them.
        assert!(KindFilter::Series.allows(&with_kind(MediaKind::Series)));
        assert!(KindFilter::Series.allows(&with_kind(MediaKind::Season)));
        assert!(KindFilter::Series.allows(&with_kind(MediaKind::Episode)));
        assert!(!KindFilter::Series.allows(&with_kind(MediaKind::Movie)));
        assert!(!KindFilter::Series.allows(&with_kind(MediaKind::LocalVideo)));
        assert!(!KindFilter::Series.allows(&with_kind(MediaKind::LocalAudio)));
        assert!(!KindFilter::Series.allows(&with_kind(MediaKind::Generic)));

        assert!(KindFilter::All.allows(&with_kind(MediaKind::LocalAudio)));
    }

    #[test]
    fn kind_filter_still_accepts_legacy_labels_when_kind_is_generic() {
        use crate::vistora::services::MediaKind;

        // Refs built by older/other producers carry only the label
        // (kind = Generic via the Default spread): filter outcomes for
        // the legacy values must be exactly what they were.
        for (label, movies, series) in [
            ("movie", true, false),
            (" MOVIE ", true, false),
            ("series", false, true),
            ("Series", false, true),
            ("podcast", false, false),
            ("", false, false),
        ] {
            let item = MediaRef {
                kind: MediaKind::Generic,
                ..media("x", "X", None, label, None, 0)
            };
            assert_eq!(KindFilter::Movies.allows(&item), movies, "{label:?}");
            assert_eq!(KindFilter::Series.allows(&item), series, "{label:?}");
            assert!(KindFilter::All.allows(&item), "{label:?}");
        }
    }

    #[test]
    fn kind_filter_applied_through_apply() {
        let items = shelf();
        let movies = CatalogFilters {
            kind: KindFilter::Movies,
            ..CatalogFilters::default()
        };
        let series = CatalogFilters {
            kind: KindFilter::Series,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&movies.apply(&items)), ["a", "c"]);
        assert_eq!(ids(&series.apply(&items)), ["b", "d"]);
    }

    #[test]
    fn year_from_is_inclusive_and_excludes_unknown_years() {
        let items = shelf();
        let filters = CatalogFilters {
            year_from: Some(2020),
            ..CatalogFilters::default()
        };
        // Both 2020 items survive (bound is inclusive); the year-less
        // "c" is excluded even though no upper bound is set.
        assert_eq!(ids(&filters.apply(&items)), ["b", "e"]);
    }

    #[test]
    fn year_to_is_inclusive_and_excludes_unknown_years() {
        let items = shelf();
        let filters = CatalogFilters {
            year_to: Some(2001),
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["a", "d"]);
    }

    #[test]
    fn year_range_combines_both_bounds() {
        let items = shelf();
        let filters = CatalogFilters {
            year_from: Some(2000),
            year_to: Some(2010),
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["a"]);
    }

    #[test]
    fn unknown_year_passes_when_no_bound_is_set() {
        let items = shelf();
        let applied = CatalogFilters::default().apply(&items);
        assert_eq!(ids(&applied), ["a", "b", "c", "d", "e"]);
    }

    #[test]
    fn min_quality_is_inclusive_and_excludes_unknown_quality() {
        let items = shelf();
        let filters = CatalogFilters {
            min_quality: Some(1080),
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b", "e"]);
    }

    #[test]
    fn no_quality_floor_keeps_unknown_quality() {
        let items = shelf();
        let applied = CatalogFilters::default().apply(&items);
        assert!(ids(&applied).contains(&"c"));
    }

    #[test]
    fn min_seeds_zero_keeps_zero_seed_items() {
        let items = shelf();
        let applied = CatalogFilters::default().apply(&items);
        assert!(ids(&applied).contains(&"c"));
    }

    #[test]
    fn min_seeds_is_inclusive_and_drops_zero_seed_archive_hits() {
        let items = shelf();
        let filters = CatalogFilters {
            min_seeds: 10,
            ..CatalogFilters::default()
        };
        // "a" sits exactly on the floor and stays; "c" (0 seeds, as an
        // archive/local hit would carry) and "d" (5) drop.
        assert_eq!(ids(&filters.apply(&items)), ["a", "b", "e"]);
    }

    #[test]
    fn filters_combine() {
        let items = shelf();
        let filters = CatalogFilters {
            kind: KindFilter::Series,
            year_from: Some(2000),
            min_quality: Some(720),
            min_seeds: 10,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b"]);
    }

    #[test]
    fn relevance_sort_preserves_input_order_after_filtering() {
        let items = shelf();
        let filters = CatalogFilters {
            min_seeds: 5,
            sort: SortOrder::Relevance,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["a", "b", "d", "e"]);
    }

    #[test]
    fn year_newest_sorts_descending_with_unknown_years_last() {
        let items = shelf();
        let filters = CatalogFilters {
            sort: SortOrder::YearNewest,
            ..CatalogFilters::default()
        };
        // The 2020 tie keeps input order (b before e); year-less "c" last.
        assert_eq!(ids(&filters.apply(&items)), ["b", "e", "a", "d", "c"]);
    }

    #[test]
    fn quality_highest_sorts_descending_with_unknown_quality_last() {
        let items = shelf();
        let filters = CatalogFilters {
            sort: SortOrder::QualityHighest,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b", "e", "a", "d", "c"]);
    }

    #[test]
    fn seeds_highest_sorts_descending() {
        let items = shelf();
        let filters = CatalogFilters {
            sort: SortOrder::SeedsHighest,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b", "e", "a", "d", "c"]);
    }

    #[test]
    fn title_asc_is_case_insensitive() {
        let items = shelf();
        let filters = CatalogFilters {
            sort: SortOrder::TitleAsc,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b", "a", "c", "d", "e"]);
    }

    /// Every sort must leave equal keys in input order; feed all-equal
    /// keys and expect the input sequence back from each ordering.
    #[test]
    fn all_sorts_are_stable_on_ties() {
        let tied = vec![
            media("first", "Same", Some(2000), "movie", Some(720), 7),
            media("second", "same", Some(2000), "movie", Some(720), 7),
            media("third", "SAME", Some(2000), "movie", Some(720), 7),
        ];
        for sort in [
            SortOrder::Relevance,
            SortOrder::YearNewest,
            SortOrder::QualityHighest,
            SortOrder::SeedsHighest,
            SortOrder::TitleAsc,
        ] {
            let filters = CatalogFilters {
                sort,
                ..CatalogFilters::default()
            };
            assert_eq!(
                ids(&filters.apply(&tied)),
                ["first", "second", "third"],
                "{sort:?} must be stable"
            );
        }
    }

    #[test]
    fn stable_sort_keeps_tied_items_in_input_order_when_interleaved() {
        let items = vec![
            media("a", "A", None, "movie", None, 5),
            media("b", "B", None, "movie", None, 9),
            media("c", "C", None, "movie", None, 9),
            media("d", "D", None, "movie", None, 5),
        ];
        let filters = CatalogFilters {
            sort: SortOrder::SeedsHighest,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b", "c", "a", "d"]);
    }

    #[test]
    fn active_filter_count_is_zero_by_default() {
        assert_eq!(CatalogFilters::default().active_filter_count(), 0);
    }

    #[test]
    fn active_filter_count_counts_each_restriction_once() {
        let base = CatalogFilters::default();
        let kind_only = CatalogFilters {
            kind: KindFilter::Movies,
            ..base
        };
        assert_eq!(kind_only.active_filter_count(), 1);
        let year_from_only = CatalogFilters {
            year_from: Some(2000),
            ..base
        };
        assert_eq!(year_from_only.active_filter_count(), 1);
        let year_to_only = CatalogFilters {
            year_to: Some(2010),
            ..base
        };
        assert_eq!(year_to_only.active_filter_count(), 1);
        let quality_only = CatalogFilters {
            min_quality: Some(720),
            ..base
        };
        assert_eq!(quality_only.active_filter_count(), 1);
        let seeds_only = CatalogFilters {
            min_seeds: 1,
            ..base
        };
        assert_eq!(seeds_only.active_filter_count(), 1);
        assert_eq!(
            CatalogFilters {
                kind: KindFilter::Series,
                year_from: Some(2000),
                year_to: Some(2010),
                min_quality: Some(720),
                min_seeds: 10,
                ..base
            }
            .active_filter_count(),
            5
        );
    }

    #[test]
    fn active_filter_count_ignores_sort_and_zero_seed_floor() {
        let filters = CatalogFilters {
            sort: SortOrder::TitleAsc,
            min_seeds: 0,
            ..CatalogFilters::default()
        };
        assert_eq!(filters.active_filter_count(), 0);
    }
}
