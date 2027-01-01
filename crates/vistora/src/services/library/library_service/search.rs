use crate::services::MediaRef;
use playr::backend::{library, media};

use super::directories::directories_with;
use super::media_ref::media_ref_for;
use super::scan::list_local_with;

#[must_use]
pub(crate) fn find_local_with(settings_dirs: &[String], query: &str) -> Option<MediaRef> {
    let path = library::search(&directories_with(settings_dirs), query)?;
    Some(media_ref_for(&path))
}

#[must_use]
pub(crate) fn search_local_structured(
    settings_dirs: &[String],
    query: &crate::services::query_translation::StructuredQuery,
    raw: &str,
) -> Vec<MediaRef> {
    let dirs = directories_with(settings_dirs);
    let mut candidates: Vec<MediaRef> = if !query.terms.is_empty() {
        library::search_all(&dirs, &query.terms)
            .iter()
            .map(|path| media_ref_for(path))
            .collect()
    } else if query.has_constraints() {
        list_local_with(settings_dirs)
    } else {
        library::search_all(&dirs, &query.search_text(raw))
            .iter()
            .map(|path| media_ref_for(path))
            .collect()
    };
    candidates.retain(|media| query.local_passes(media));
    candidates.sort_by_key(|media| local_episode_tier(media, query));
    candidates.truncate(LOCAL_SEARCH_LIMIT);
    candidates
}

const LOCAL_SEARCH_LIMIT: usize = 24;

#[must_use]
pub(crate) fn local_episode_tier(
    media: &MediaRef,
    query: &crate::services::query_translation::StructuredQuery,
) -> u8 {
    let Some(season) = query.season else {
        return 0;
    };
    let info = media
        .episode_label
        .as_deref()
        .map(playr::backend::release::parse);
    let (ref_season, ref_episode) = info.map_or((None, None), |info| (info.season, info.episode));
    query.episode.map_or_else(
        || {
            if ref_season == Some(season) { 0 } else { 4 }
        },
        |wanted| {
            if ref_season == Some(season) && ref_episode == Some(wanted) {
                0
            } else if ref_season == Some(season) && ref_episode.is_none() {
                2
            } else {
                4
            }
        },
    )
}

#[must_use]
pub(crate) fn classify(target: &str) -> TargetKind {
    if media::is_magnet(target) {
        TargetKind::Magnet
    } else if media::is_existing_path(target) {
        TargetKind::LocalFile
    } else if media::is_direct_media(target) || media::is_local_host(target) {
        TargetKind::DirectMedia
    } else if media::is_url(target) {
        TargetKind::WebPage
    } else {
        TargetKind::Title
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TargetKind {
    Magnet,
    LocalFile,
    DirectMedia,
    WebPage,
    Title,
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::{local_episode_tier, search_local_structured};
    use crate::services::MediaRef;

    fn ref_at(path: &str, added_at: Option<SystemTime>) -> MediaRef {
        MediaRef {
            id: path.to_string(),
            title: path.to_string(),
            play_target: Some(path.to_string()),
            added_at,
            ..MediaRef::default()
        }
    }

    #[test]
    fn local_episode_tier_mirrors_cli_exact_pack_rest() {
        use crate::services::query_translation::translate;

        let query = translate("Dark S01E02", &[]);
        let mut exact = ref_at("/lib/Dark.S01E02.mkv", None);
        exact.episode_label = Some("S01E02".to_string());
        let mut pack = ref_at("/lib/Dark.S01.mkv", None);
        pack.episode_label = Some("S01".to_string());
        let mut other_episode = ref_at("/lib/Dark.S01E03.mkv", None);
        other_episode.episode_label = Some("S01E03".to_string());
        let plain = ref_at("/lib/Dark (2020).mkv", None);

        assert_eq!(local_episode_tier(&exact, &query), 0);
        assert_eq!(local_episode_tier(&pack, &query), 2);
        assert_eq!(local_episode_tier(&other_episode, &query), 4);
        assert_eq!(local_episode_tier(&plain, &query), 4);

        let movie_query = translate("Dark", &[]);
        assert_eq!(local_episode_tier(&exact, &movie_query), 0);
        assert_eq!(local_episode_tier(&plain, &movie_query), 0);
    }

    #[test]
    fn search_local_structured_returns_all_matches_not_just_best() {
        use crate::services::query_translation::translate;

        let dir = tempfile::tempdir().expect("tempdir");
        for name in ["Dune (1984).mkv", "Dune (2021).mkv", "Other (2020).mkv"] {
            std::fs::write(dir.path().join(name), b"x").expect("video");
        }
        let dirs = vec![dir.path().to_string_lossy().into_owned()];

        let query = translate("Dune", &[]);
        let hits = search_local_structured(&dirs, &query, "Dune");
        let ids: Vec<&str> = hits.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids.len(), 2, "hits: {ids:?}");
        assert!(ids.iter().any(|id| id.contains("1984")), "{ids:?}");
        assert!(ids.iter().any(|id| id.contains("2021")), "{ids:?}");

        let query = translate("Dune before 2020", &[]);
        let hits = search_local_structured(&dirs, &query, "Dune before 2020");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].id.contains("1984"), "{}", hits[0].id);
    }

    #[test]
    fn search_local_structured_matches_person_and_genre_from_nfo() {
        use crate::services::query_translation::{genre_vocab, translate};

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("Ensemble (2020).mkv"), b"x").expect("video");
        std::fs::write(
            dir.path().join("Ensemble (2020).nfo"),
            "<movie><title>Ensemble</title><year>2020</year>\
             <genre>Drama</genre>\
             <actor><name>Jane Doe</name><role>Lead</role></actor>\
             <director>Dir One</director></movie>",
        )
        .expect("nfo");
        std::fs::write(dir.path().join("Other (2019).mkv"), b"x").expect("video");
        let dirs = vec![dir.path().to_string_lossy().into_owned()];
        let vocab = genre_vocab();

        let query = translate("with Jane Doe", &vocab);
        let hits = search_local_structured(&dirs, &query, "with Jane Doe");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].id.contains("Ensemble"), "{}", hits[0].id);

        let query = translate("directed by Dir One", &vocab);
        let hits = search_local_structured(&dirs, &query, "directed by Dir One");
        assert_eq!(hits.len(), 1, "{hits:?}");

        let query = translate("with Nobody Here", &vocab);
        assert_eq!(
            search_local_structured(&dirs, &query, "with Nobody Here"),
            Vec::<MediaRef>::new()
        );

        let query = translate("Drama movies", &vocab);
        let hits = search_local_structured(&dirs, &query, "Drama movies");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].id.contains("Ensemble"), "{}", hits[0].id);
    }
}
