use super::super::super::super::{MediaKind, MediaRef};
use super::{CatalogFilters, sanitize_min_rating};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum KindFilter {
    #[default]
    All,
    Movies,
    Series,
}

impl KindFilter {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            KindFilter::All => "All",
            KindFilter::Movies => "Movies",
            KindFilter::Series => "TV Series",
        }
    }

    #[must_use]
    pub const fn allows(self, media: &MediaRef) -> bool {
        match self {
            KindFilter::All => true,
            KindFilter::Movies => matches!(
                media.kind,
                MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef
            ),
            KindFilter::Series => matches!(
                media.kind,
                MediaKind::Series | MediaKind::Season | MediaKind::Episode
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SortOrder {
    #[default]
    Relevance,
    YearNewest,
    QualityHighest,
    SeedsHighest,
    TitleAsc,
}

impl SortOrder {
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            SortOrder::Relevance => SortOrder::YearNewest,
            SortOrder::YearNewest => SortOrder::QualityHighest,
            SortOrder::QualityHighest => SortOrder::SeedsHighest,
            SortOrder::SeedsHighest => SortOrder::TitleAsc,
            SortOrder::TitleAsc => SortOrder::Relevance,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum YearPreset {
    #[default]
    Any,
    Decade2020s,
    Decade2010s,
    Pre2010,
}

impl YearPreset {
    #[must_use]
    pub const fn bounds(self) -> (Option<i64>, Option<i64>) {
        match self {
            YearPreset::Any => (None, None),
            YearPreset::Decade2020s => (Some(2020), Some(2029)),
            YearPreset::Decade2010s => (Some(2010), Some(2019)),
            YearPreset::Pre2010 => (None, Some(2009)),
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            YearPreset::Any => "Any",
            YearPreset::Decade2020s => "2020s",
            YearPreset::Decade2010s => "2010s",
            YearPreset::Pre2010 => "pre-2010",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            YearPreset::Any => YearPreset::Decade2020s,
            YearPreset::Decade2020s => YearPreset::Decade2010s,
            YearPreset::Decade2010s => YearPreset::Pre2010,
            YearPreset::Pre2010 => YearPreset::Any,
        }
    }

    #[must_use]
    pub fn from_filters(filters: &CatalogFilters) -> Option<Self> {
        [
            Self::Any,
            Self::Decade2020s,
            Self::Decade2010s,
            Self::Pre2010,
        ]
        .into_iter()
        .find(|preset| preset.bounds() == (filters.year_from, filters.year_to))
    }

    pub const fn apply_to(self, filters: &mut CatalogFilters) {
        let (from, to) = self.bounds();
        filters.year_from = from;
        filters.year_to = to;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SeedPreset {
    #[default]
    Any,
    AtLeast10,
    AtLeast100,
}

impl SeedPreset {
    #[must_use]
    pub const fn min_seeds(self) -> i64 {
        match self {
            SeedPreset::Any => 0,
            SeedPreset::AtLeast10 => 10,
            SeedPreset::AtLeast100 => 100,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            SeedPreset::Any => "Any",
            SeedPreset::AtLeast10 => "10+",
            SeedPreset::AtLeast100 => "100+",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            SeedPreset::Any => SeedPreset::AtLeast10,
            SeedPreset::AtLeast10 => SeedPreset::AtLeast100,
            SeedPreset::AtLeast100 => SeedPreset::Any,
        }
    }

    #[must_use]
    pub fn from_filters(filters: &CatalogFilters) -> Option<Self> {
        [Self::Any, Self::AtLeast10, Self::AtLeast100]
            .into_iter()
            .find(|preset| preset.min_seeds() == filters.min_seeds)
    }

    pub const fn apply_to(self, filters: &mut CatalogFilters) {
        filters.min_seeds = self.min_seeds();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum WatchedStatus {
    #[default]
    Any,
    Watched,
    Unwatched,
}

impl WatchedStatus {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Any => "Any",
            Self::Watched => "Watched",
            Self::Unwatched => "Unwatched",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Any => Self::Watched,
            Self::Watched => Self::Unwatched,
            Self::Unwatched => Self::Any,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Watched => "watched",
            Self::Unwatched => "unwatched",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        match text.as_str() {
            "any" => Some(Self::Any),
            "watched" => Some(Self::Watched),
            "unwatched" => Some(Self::Unwatched),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RatingPreset {
    #[default]
    Any,
    AtLeast7,
    AtLeast8,
}

impl RatingPreset {
    #[must_use]
    pub const fn min_rating(self) -> Option<f64> {
        match self {
            Self::Any => None,
            Self::AtLeast7 => Some(7.0),
            Self::AtLeast8 => Some(8.0),
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Any => "Any",
            Self::AtLeast7 => "7+",
            Self::AtLeast8 => "8+",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Any => Self::AtLeast7,
            Self::AtLeast7 => Self::AtLeast8,
            Self::AtLeast8 => Self::Any,
        }
    }

    #[must_use]
    pub fn from_filters(filters: &CatalogFilters) -> Option<Self> {
        let floor = sanitize_min_rating(filters.min_rating);
        [Self::Any, Self::AtLeast7, Self::AtLeast8]
            .into_iter()
            .find(|preset| preset.min_rating() == floor)
    }

    pub const fn apply_to(self, filters: &mut CatalogFilters) {
        filters.min_rating = self.min_rating();
    }
}
