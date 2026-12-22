use super::super::super::MediaRef;
#[cfg(test)]
use super::super::super::catalog_service::CatalogFilters;
use super::super::super::catalog_service::KindFilter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QueryKind {
    Movie,
    Series,
}

impl QueryKind {
    #[must_use]
    pub const fn tmdb_media_type(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Series => "tv",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StructuredQuery {
    pub terms: String,
    pub kind: Option<QueryKind>,
    pub year_from: Option<i64>,
    pub year_to: Option<i64>,
    pub genres: Vec<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub person_terms: Vec<String>,
}

impl StructuredQuery {
    #[must_use]
    #[cfg(test)]
    pub const fn episode_pair(&self) -> Option<(u32, u32)> {
        match (self.season, self.episode) {
            (Some(season), Some(episode)) => Some((season, episode)),
            _ => None,
        }
    }

    #[must_use]
    pub const fn single_year(&self) -> Option<i64> {
        match (self.year_from, self.year_to) {
            (Some(from), Some(to)) if from == to => Some(from),
            _ => None,
        }
    }

    #[must_use]
    pub const fn has_constraints(&self) -> bool {
        self.kind.is_some()
            || self.year_from.is_some()
            || self.year_to.is_some()
            || !self.genres.is_empty()
            || self.season.is_some()
            || self.episode.is_some()
            || !self.person_terms.is_empty()
    }

    #[must_use]
    pub fn search_text(&self, raw: &str) -> String {
        if self.terms.is_empty() {
            raw.trim().to_string()
        } else {
            self.terms.clone()
        }
    }

    #[must_use]
    pub fn local_passes(&self, media: &MediaRef) -> bool {
        self.person_passes(media)
            && self.genres_pass(media)
            && self.year_passes(media)
            && self.kind_passes(media)
    }

    #[must_use]
    pub fn tmdb_passes(&self, media: &MediaRef) -> bool {
        self.genres_pass(media) && self.year_passes(media) && self.kind_passes(media)
    }

    fn person_passes(&self, media: &MediaRef) -> bool {
        self.person_terms.iter().all(|term| {
            let needle = playr::backend::normalize(term);
            if needle.is_empty() {
                return true;
            }
            media.cast.iter().chain(media.director.iter()).any(|name| {
                let candidate = playr::backend::normalize(name);
                candidate == needle || candidate.contains(&needle)
            })
        })
    }

    fn genres_pass(&self, media: &MediaRef) -> bool {
        self.genres.iter().all(|genre| {
            let wanted = playr::backend::normalize(genre);
            media
                .genres
                .iter()
                .any(|known| playr::backend::normalize(known) == wanted)
        })
    }

    fn year_passes(&self, media: &MediaRef) -> bool {
        if self.year_from.is_none() && self.year_to.is_none() {
            return true;
        }
        let Some(year) = media.year else {
            return false;
        };
        self.year_from.is_none_or(|from| year >= from) && self.year_to.is_none_or(|to| year <= to)
    }

    const fn kind_passes(&self, media: &MediaRef) -> bool {
        match self.kind {
            None => true,
            Some(QueryKind::Movie) => KindFilter::Movies.allows(media),
            Some(QueryKind::Series) => KindFilter::Series.allows(media),
        }
    }

    #[must_use]
    #[cfg(test)]
    pub fn to_catalog_filters(&self, base: &CatalogFilters) -> CatalogFilters {
        let mut out = base.clone();
        if out.kind == KindFilter::All {
            out.kind = match self.kind {
                Some(QueryKind::Movie) => KindFilter::Movies,
                Some(QueryKind::Series) => KindFilter::Series,
                None => KindFilter::All,
            };
        }
        out.year_from = match (out.year_from, self.year_from) {
            (Some(base), Some(query)) => Some(base.max(query)),
            (base, query) => base.or(query),
        };
        out.year_to = match (out.year_to, self.year_to) {
            (Some(base), Some(query)) => Some(base.min(query)),
            (base, query) => base.or(query),
        };
        for genre in &self.genres {
            if !out
                .genres
                .iter()
                .any(|known| known.to_lowercase() == genre.to_lowercase())
            {
                out.genres.push(genre.clone());
            }
        }
        out
    }
}
