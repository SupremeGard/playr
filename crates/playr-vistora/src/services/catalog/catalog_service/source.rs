use super::super::super::{MediaRef, kind_label_for};
use super::filters::KindFilter;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ExploreSource {
    #[default]
    Library,
    Trending,
    Popular,
}

impl ExploreSource {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Library => "Library",
            Self::Trending => "Trending",
            Self::Popular => "Popular",
        }
    }

    #[must_use]
    pub const fn is_remote(self) -> bool {
        matches!(self, Self::Trending | Self::Popular)
    }

    #[must_use]
    pub fn tmdb_media_types(self, kind: KindFilter) -> Vec<&'static str> {
        if !self.is_remote() {
            return Vec::new();
        }
        match kind {
            KindFilter::All => vec!["movie", "tv"],
            KindFilter::Movies => vec!["movie"],
            KindFilter::Series => vec!["tv"],
        }
    }
}

pub(crate) fn effective_id(media: &MediaRef) -> String {
    if let Some(tmdb) = media
        .external_ids
        .tmdb
        .as_deref()
        .filter(|id| !id.is_empty())
    {
        return format!("tmdb:{}:{tmdb}", kind_label_for(media.kind));
    }
    if !media.id.is_empty() {
        return format!("id:{}", media.id);
    }
    format!("title:{}:{:?}", media.title.to_lowercase(), media.year)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct PagedCatalog {
    items: Vec<MediaRef>,
    page: u32,
    total_pages: Option<u32>,
}

impl PagedCatalog {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            page: 0,
            total_pages: None,
        }
    }

    #[must_use]
    pub fn items(&self) -> &[MediaRef] {
        &self.items
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[must_use]
    pub const fn page(&self) -> u32 {
        self.page
    }

    #[must_use]
    pub const fn total_pages(&self) -> Option<u32> {
        self.total_pages
    }

    #[must_use]
    pub fn has_next(&self) -> bool {
        self.total_pages
            .is_some_and(|total| self.page > 0 && self.page < total)
    }

    #[must_use]
    pub fn next_page(&self) -> Option<u32> {
        self.has_next().then_some(self.page + 1)
    }

    pub fn append_page(&mut self, page: u32, total_pages: u32, page_items: Vec<MediaRef>) -> usize {
        let page = page.max(1);
        let raw_empty = page_items.is_empty();
        let mut seen: std::collections::HashSet<String> =
            self.items.iter().map(effective_id).collect();
        let mut added = 0;
        for item in page_items {
            if seen.insert(effective_id(&item)) {
                self.items.push(item);
                added += 1;
            }
        }
        self.page = self.page.max(page);
        self.total_pages = Some(if raw_empty {
            page
        } else {
            total_pages.max(page)
        });
        added
    }

    pub fn reset(&mut self) {
        self.items.clear();
        self.page = 0;
        self.total_pages = None;
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::super::{ExternalIds, MediaKind, MediaRef};
    use super::super::filters::KindFilter;
    use super::*;

    fn media(
        id: &str,
        title: &str,
        year: Option<i64>,
        kind: &str,
        quality: Option<u32>,
        seeds: i64,
    ) -> MediaRef {
        use crate::services::MediaKind;

        MediaRef {
            id: id.to_string(),
            title: title.to_string(),
            year,
            kind: MediaKind::from_legacy_label(kind).unwrap_or(MediaKind::Generic),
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
            ..MediaRef::default()
        }
    }

    fn ids(items: &[MediaRef]) -> Vec<&str> {
        items.iter().map(|item| item.id.as_str()).collect()
    }

    fn tmdb_media(kind: MediaKind, tmdb_id: &str, title: &str) -> MediaRef {
        MediaRef {
            kind,
            external_ids: ExternalIds {
                tmdb: Some(tmdb_id.to_string()),
                ..ExternalIds::default()
            },
            ..media(&format!("tmdb-x-{tmdb_id}"), title, Some(2020), "", None, 0)
        }
    }

    #[test]
    fn explore_source_defaults_to_library_and_maps_kind_to_tmdb_types() {
        assert_eq!(ExploreSource::default(), ExploreSource::Library);
        assert_eq!(ExploreSource::Library.label(), "Library");
        assert_eq!(ExploreSource::Trending.label(), "Trending");
        assert_eq!(ExploreSource::Popular.label(), "Popular");
        assert!(!ExploreSource::Library.is_remote());
        assert!(ExploreSource::Trending.is_remote());
        assert!(ExploreSource::Popular.is_remote());
        assert_eq!(
            ExploreSource::Library
                .tmdb_media_types(KindFilter::All)
                .len(),
            0
        );
        assert_eq!(
            ExploreSource::Trending.tmdb_media_types(KindFilter::All),
            ["movie", "tv"]
        );
        assert_eq!(
            ExploreSource::Popular.tmdb_media_types(KindFilter::Movies),
            ["movie"]
        );
        assert_eq!(
            ExploreSource::Trending.tmdb_media_types(KindFilter::Series),
            ["tv"]
        );
    }

    #[test]
    fn paged_catalog_appends_and_dedups_by_tmdb_id() {
        let mut catalog = PagedCatalog::new();
        let added = catalog.append_page(
            1,
            3,
            vec![
                tmdb_media(MediaKind::Movie, "42", "Film"),
                tmdb_media(MediaKind::Series, "42", "Show"),
            ],
        );
        assert_eq!(added, 2);
        let added = catalog.append_page(
            2,
            3,
            vec![
                tmdb_media(MediaKind::Movie, "42", "Film (dup)"),
                tmdb_media(MediaKind::Movie, "43", "Sequel"),
            ],
        );
        assert_eq!(added, 1);
        assert_eq!(catalog.items().len(), 3);
        assert_eq!(catalog.page(), 2);
        assert_eq!(catalog.total_pages(), Some(3));
        assert!(catalog.has_next());
        assert_eq!(catalog.next_page(), Some(3));
    }

    #[test]
    fn paged_catalog_generic_tmdb_dedups_and_differs_from_movie() {
        let generic = tmdb_media(MediaKind::Generic, "42", "Film");
        let generic_dup = tmdb_media(MediaKind::Generic, "42", "Film (dup)");
        let movie = tmdb_media(MediaKind::Movie, "42", "Film");

        assert_eq!(super::effective_id(&generic), "tmdb::42");
        assert_eq!(super::effective_id(&generic_dup), "tmdb::42");
        assert_eq!(super::effective_id(&movie), "tmdb:movie:42");

        let mut catalog = PagedCatalog::new();
        assert_eq!(catalog.append_page(1, 2, vec![generic]), 1);
        assert_eq!(catalog.append_page(2, 2, vec![generic_dup]), 0);
        let added = catalog.append_page(2, 2, vec![tmdb_media(MediaKind::Movie, "42", "Film")]);
        assert_eq!(added, 1);
        assert_eq!(catalog.items().len(), 2);
    }

    #[test]
    fn paged_catalog_dedups_by_id_without_tmdb() {
        let mut catalog = PagedCatalog::new();
        catalog.append_page(1, 1, vec![media("a", "A", None, "movie", None, 0)]);
        let added = catalog.append_page(
            1,
            1,
            vec![
                media("a", "A dup", None, "movie", None, 0),
                media("b", "B", None, "movie", None, 0),
            ],
        );
        assert_eq!(added, 1);
        assert_eq!(ids(catalog.items()), ["a", "b"]);
    }

    #[test]
    fn paged_catalog_last_page_detection_and_empty_page_stops() {
        let mut catalog = PagedCatalog::new();
        assert!(!catalog.has_next());
        assert_eq!(catalog.next_page(), None);
        catalog.append_page(2, 2, vec![media("a", "A", None, "movie", None, 0)]);
        assert!(!catalog.has_next(), "page == total_pages is the last page");
        assert_eq!(catalog.next_page(), None);

        let mut catalog = PagedCatalog::new();
        catalog.append_page(1, 5, vec![media("a", "A", None, "movie", None, 0)]);
        assert!(catalog.has_next());
        catalog.append_page(2, 5, Vec::new());
        assert!(!catalog.has_next(), "empty page must stop pagination");
    }

    #[test]
    fn paged_catalog_reset_clears_items_and_page() {
        let mut catalog = PagedCatalog::new();
        catalog.append_page(1, 2, vec![media("a", "A", None, "movie", None, 0)]);
        catalog.reset();
        assert!(catalog.is_empty());
        assert_eq!(catalog.page(), 0);
        assert_eq!(catalog.total_pages(), None);
        assert!(!catalog.has_next());
    }
}
