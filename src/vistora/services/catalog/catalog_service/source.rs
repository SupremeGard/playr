use super::super::super::{kind_label_for, MediaRef};
use super::filters::KindFilter;

/// Which source the Explore page is browsing (issue #37).
///
/// `Library` is the historical behaviour: the already-loaded local
/// library vec, filtered client-side, no paging. `Trending`/`Popular`
/// browse real TMDB lists one page at a time (see
/// [`PagedCatalog`]); the title-query search engines are *not* involved
/// in browsing — they are title-driven only, with no browse/pagination
/// API. Moderation contract: TMDB rows are adult-filtered at parse time
/// in `metadata_service` (`adult == true` rejected), and local-library
/// rows were already filtered upstream at load (app.rs `#2`
/// `is_visible` retention), so everything accumulated here is
/// display-visible by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ExploreSource {
    /// Local library (default; existing behaviour, byte-identical).
    #[default]
    Library,
    /// TMDB trending (today), paged.
    Trending,
    /// TMDB popular, paged.
    Popular,
}

impl ExploreSource {
    /// Tab label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Library => "Library",
            Self::Trending => "Trending",
            Self::Popular => "Popular",
        }
    }

    /// Whether this source is a remote (TMDB) list rather than the
    /// local library.
    #[must_use]
    pub const fn is_remote(self) -> bool {
        matches!(self, Self::Trending | Self::Popular)
    }

    /// TMDB `media_type` values to fetch for the given kind filter:
    /// Movies → `["movie"]`, Series → `["tv"]`, All → both. The Library
    /// fetches nothing (empty), so callers can dispatch uniformly.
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

/// Effective identity used for paging dedup: the structured TMDB id
/// (kind + numeric id, so movie 42 and tv 42 stay distinct) when the
/// ref carries one, else the stable `MediaRef::id`. TMDB list pages can
/// overlap as rankings shift between fetches, so "load more" must not
/// show the same title twice just under a regenerated `id`.
pub(crate) fn effective_id(media: &MediaRef) -> String {
    if let Some(tmdb) = media
        .external_ids
        .tmdb
        .as_deref()
        .filter(|id| !id.is_empty())
    {
        // `kind_label_for` on the structured kind unconditionally
        // ("movie"/"series"/"audio", and "" for Generic — so a Generic
        // TMDB 42 keys as `tmdb::42`, distinct from `tmdb:movie:42`).
        return format!("tmdb:{}:{tmdb}", kind_label_for(media.kind));
    }
    if !media.id.is_empty() {
        return format!("id:{}", media.id);
    }
    format!("title:{}:{:?}", media.title.to_lowercase(), media.year)
}

/// Accumulator for one remote Explore source's loaded pages (issue
/// #37): items appended page by page, deduplicated by effective id
/// (`effective_id`), with last-page detection from the server's
/// `total_pages`.
///
/// Pure: no I/O. Callers fetch a page (TMDB `page=N`, 1-based), then
/// [`PagedCatalog::append_page`]; [`super::CatalogFilters::apply`] runs over
/// [`PagedCatalog::items`] exactly as it runs over the library slice.
/// An empty fetched page exhausts the list even if `total_pages`
/// claimed more pages exist, so a shifting tail cannot page forever.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct PagedCatalog {
    items: Vec<MediaRef>,
    page: u32,
    total_pages: Option<u32>,
}

impl PagedCatalog {
    /// An empty accumulator (no page loaded yet).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            page: 0,
            total_pages: None,
        }
    }

    /// Loaded titles, in fetch order (first occurrence wins on dedup).
    #[must_use]
    pub fn items(&self) -> &[MediaRef] {
        &self.items
    }

    /// Whether nothing has been loaded.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Highest loaded page number (0 before any page).
    #[must_use]
    pub const fn page(&self) -> u32 {
        self.page
    }

    /// Server-reported total pages from the latest append, if any.
    #[must_use]
    pub const fn total_pages(&self) -> Option<u32> {
        self.total_pages
    }

    /// Whether another page may exist: a page was loaded, its number is
    /// below the last known `total_pages`, and no empty page ended the
    /// list early.
    #[must_use]
    pub fn has_next(&self) -> bool {
        self.total_pages
            .is_some_and(|total| self.page > 0 && self.page < total)
    }

    /// The next 1-based page to fetch, or `None` at/past the last page.
    #[must_use]
    pub fn next_page(&self) -> Option<u32> {
        self.has_next().then_some(self.page + 1)
    }

    /// Append one fetched page, dropping items whose effective id was
    /// already loaded. Returns how many items were actually added.
    /// `page` is clamped to 1-based; the stored page advances to it (a
    /// re-appended earlier page does not rewind). An empty page marks
    /// the list exhausted (see type docs).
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
        // An empty fetched page exhausts the list (see type docs); a
        // server total below the fetched page can only mean "last".
        self.total_pages = Some(if raw_empty {
            page
        } else {
            total_pages.max(page)
        });
        added
    }

    /// Drop every loaded page (source or kind-filter switch).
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
        use crate::vistora::services::MediaKind;

        MediaRef {
            id: id.to_string(),
            title: title.to_string(),
            year,
            // Fixtures pass the legacy label spellings; derive the
            // structured kind from them so fixtures stay meaningful
            // under the structured-only `allows`.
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
            // `external_ids` = default via the spread.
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
        // Kind filter maps to TMDB media_type(s); Library fetches nothing.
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
        // Same TMDB id+kind in a later page is a dup even with a
        // different MediaRef.id; same numeric id as the other kind is not.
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
        // Generic refs key on the structured kind alone: `kind_label_for`
        // yields "" for Generic, so the effective id is `tmdb::42`.
        let generic = tmdb_media(MediaKind::Generic, "42", "Film");
        let generic_dup = tmdb_media(MediaKind::Generic, "42", "Film (dup)");
        let movie = tmdb_media(MediaKind::Movie, "42", "Film");

        assert_eq!(super::effective_id(&generic), "tmdb::42");
        assert_eq!(super::effective_id(&generic_dup), "tmdb::42");
        assert_eq!(super::effective_id(&movie), "tmdb:movie:42");

        let mut catalog = PagedCatalog::new();
        assert_eq!(catalog.append_page(1, 2, vec![generic]), 1);
        // Same Generic TMDB id is a dup...
        assert_eq!(catalog.append_page(2, 2, vec![generic_dup]), 0);
        // ...but Movie TMDB 42 is a distinct effective id.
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

        // An empty page exhausts the list even if total_pages says more
        // (guards against fetching forever past the real end).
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
