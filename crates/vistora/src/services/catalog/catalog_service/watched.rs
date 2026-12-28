use std::collections::HashSet;

use super::super::super::{MediaKind, MediaRef};

#[must_use]
pub(crate) fn watched_key_title(title: &str) -> String {
    let clean = playr::backend::normalize(&playr::backend::release::parse(title).clean_title);
    if clean.is_empty() {
        return format!("title:{}", playr::backend::normalize(title));
    }
    format!("title:{clean}")
}

#[must_use]
pub(crate) fn watched_key_tmdb(bucket: &str, tmdb_id: &str) -> String {
    format!(
        "tmdb:{}:{}",
        bucket.trim().to_ascii_lowercase(),
        tmdb_id.trim()
    )
}

const fn tmdb_bucket(media: &MediaRef) -> Option<&'static str> {
    match media.kind {
        MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef => Some("movie"),
        MediaKind::Series | MediaKind::Season | MediaKind::Episode => Some("series"),
        MediaKind::LocalAudio => Some("audio"),
        MediaKind::Generic => None,
    }
}

#[must_use]
pub(crate) fn media_watched_keys(media: &MediaRef) -> Vec<String> {
    let mut keys = Vec::new();
    let title_key = watched_key_title(&media.title);
    if title_key != "title:" {
        keys.push(title_key);
    }
    if let Some(tmdb) = media
        .external_ids
        .tmdb
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        && let Some(bucket) = tmdb_bucket(media)
    {
        keys.push(watched_key_tmdb(bucket, tmdb));
    }
    keys
}

#[must_use]
pub(crate) fn media_is_watched(media: &MediaRef, watched_keys: &HashSet<String>) -> bool {
    media_watched_keys(media)
        .iter()
        .any(|key| watched_keys.contains(key))
}

#[must_use]
pub(crate) fn media_is_missing_metadata(media: &MediaRef) -> bool {
    !media.title.trim().is_empty()
        && media.overview.trim().is_empty()
        && media.genres.iter().all(|genre| genre.trim().is_empty())
        && media.rating.is_none()
        && media.year.is_none()
}

#[must_use]
pub(crate) const fn media_is_missing_artwork(media: &MediaRef) -> bool {
    media.poster_path.is_none() && media.backdrop_path.is_none()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::super::super::MediaRef;
    use super::super::filters::{CatalogFilters, WatchedStatus};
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

    fn rich(id: &str, title: &str) -> MediaRef {
        let mut item = media(id, title, Some(2020), "movie", None, 0);
        item.overview = "A synopsis.".to_string();
        item.rating = Some(8.0);
        item.genres = vec!["Drama".to_string()];
        item
    }

    #[test]
    fn issue78_watched_title_key_ignores_release_junk_but_keeps_bare_years() {
        assert_eq!(
            super::watched_key_title("Sintel.2010.1080p.BluRay.x264"),
            super::watched_key_title("Sintel")
        );
        assert_eq!(super::watched_key_title("Sintel"), "title:sintel");
        assert_eq!(super::watched_key_title("1917"), "title:1917");
    }

    #[test]
    fn issue61_watched_status_uses_caller_supplied_keys() {
        let items = vec![rich("a", "Sintel!"), rich("b", "Other Film")];
        let watched: HashSet<String> = [super::watched_key_title("sintel")].into_iter().collect();
        let only_watched = CatalogFilters {
            watched: WatchedStatus::Watched,
            ..CatalogFilters::default()
        };
        assert_eq!(
            ids(&only_watched.apply_with_watched(&items, &watched)),
            ["a"]
        );
        let unwatched = CatalogFilters {
            watched: WatchedStatus::Unwatched,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&unwatched.apply_with_watched(&items, &watched)), ["b"]);
        let empty: HashSet<String> = HashSet::new();
        assert_eq!(
            only_watched.apply_with_watched(&items, &empty),
            [] as [MediaRef; 0]
        );
        assert_eq!(
            ids(&unwatched.apply_with_watched(&items, &empty)),
            ["a", "b"]
        );
        assert_eq!(WatchedStatus::Any.next(), WatchedStatus::Watched);
        assert_eq!(WatchedStatus::Watched.next(), WatchedStatus::Unwatched);
        assert_eq!(WatchedStatus::Unwatched.next(), WatchedStatus::Any);
        assert_eq!(WatchedStatus::Watched.label(), "Watched");
        assert_eq!(WatchedStatus::Unwatched.label(), "Unwatched");
        assert_eq!(WatchedStatus::Any.label(), "Any");
    }

    #[test]
    fn issue61_watched_keys_cover_tmdb_bucket_and_normalized_title() {
        use crate::services::{ExternalIds, MediaKind};
        let mut tmdb_item = rich("x", "Completely Different Title");
        tmdb_item.kind = MediaKind::Series;
        tmdb_item.external_ids = ExternalIds {
            tmdb: Some("1399".to_string()),
            ..ExternalIds::default()
        };
        let keys = media_watched_keys(&tmdb_item);
        assert!(keys.contains(&super::watched_key_tmdb("series", "1399")));
        assert!(keys.contains(&super::watched_key_title("Completely Different Title")));
        let movie_bucket: HashSet<String> = [super::watched_key_tmdb("movie", "1399")]
            .into_iter()
            .collect();
        assert!(!media_is_watched(&tmdb_item, &movie_bucket));
        let series_bucket: HashSet<String> = [super::watched_key_tmdb("series", " 1399 ")]
            .into_iter()
            .collect();
        assert!(media_is_watched(&tmdb_item, &series_bucket));
        let blank = rich("blank", "!!!");
        assert!(
            media_watched_keys(&blank)
                .iter()
                .all(|key| key != &super::watched_key_title("!!!"))
        );
    }

    #[test]
    fn issue61_generic_kind_has_no_tmdb_watched_key() {
        use crate::services::{ExternalIds, MediaKind};

        let mut generic = rich("g", "Some Title");
        generic.kind = MediaKind::Generic;
        generic.external_ids = ExternalIds {
            tmdb: Some("1399".to_string()),
            ..ExternalIds::default()
        };
        let keys = media_watched_keys(&generic);
        assert_eq!(
            keys,
            [super::watched_key_title("Some Title")],
            "Generic refs key on title only, never on a TMDB bucket"
        );
        let series_bucket: HashSet<String> = [super::watched_key_tmdb("series", "1399")]
            .into_iter()
            .collect();
        assert!(!media_is_watched(&generic, &series_bucket));
    }

    #[test]
    fn issue61_missing_metadata_predicate_is_exact() {
        let bare = media("bare", "Bare Title", None, "movie", None, 0);
        assert!(media_is_missing_metadata(&bare));
        let mut with_overview = bare.clone();
        with_overview.overview = "Words.".to_string();
        assert!(!media_is_missing_metadata(&with_overview));
        let mut with_genre = bare.clone();
        with_genre.genres = vec!["Drama".to_string()];
        assert!(!media_is_missing_metadata(&with_genre));
        let mut blank_genre = bare.clone();
        blank_genre.genres = vec!["  ".to_string()];
        assert!(media_is_missing_metadata(&blank_genre));
        let mut with_rating = bare.clone();
        with_rating.rating = Some(5.0);
        assert!(!media_is_missing_metadata(&with_rating));
        let mut with_year = bare.clone();
        with_year.year = Some(2001);
        assert!(!media_is_missing_metadata(&with_year));
        let titleless = media("t", "   ", None, "movie", None, 0);
        assert!(!media_is_missing_metadata(&titleless));

        let items = vec![bare, rich("full", "Full")];
        let only_missing = CatalogFilters {
            missing_metadata_only: true,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&only_missing.apply(&items)), ["bare"]);
        assert_eq!(
            ids(&CatalogFilters::default().apply(&items)),
            ["bare", "full"]
        );
    }

    #[test]
    fn issue61_missing_artwork_predicate_and_filter() {
        use std::path::PathBuf;
        let neither = rich("neither", "No Art");
        let mut poster_only = rich("poster", "Poster");
        poster_only.poster_path = Some(PathBuf::from("p.jpg"));
        let mut backdrop_only = rich("backdrop", "Backdrop");
        backdrop_only.backdrop_path = Some(PathBuf::from("b.jpg"));
        assert!(media_is_missing_artwork(&neither));
        assert!(!media_is_missing_artwork(&poster_only));
        assert!(!media_is_missing_artwork(&backdrop_only));
        let items = vec![neither, poster_only, backdrop_only];
        let only_missing = CatalogFilters {
            missing_artwork_only: true,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&only_missing.apply(&items)), ["neither"]);
    }
}
