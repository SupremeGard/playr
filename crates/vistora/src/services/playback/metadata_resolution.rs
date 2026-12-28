use super::super::episode_label::episode_code;
use super::super::episode_service::{SeriesEpisodes, next_unwatched};
use super::super::{MediaKind, MediaRef};
use super::playback_service::tv_episode_coordinates;

fn clean_metadata_title(title: &str) -> Option<&str> {
    let trimmed = title.trim();
    (!trimmed.is_empty()
        && !playr::backend::media::is_magnet(trimmed)
        && !playr::backend::media::is_url(trimmed))
    .then_some(trimmed)
}

#[must_use]
pub(crate) fn metadata_title_resolvable(media: &MediaRef) -> bool {
    media.play_target.is_none()
        && matches!(
            media.kind,
            MediaKind::Movie | MediaKind::Series | MediaKind::Season | MediaKind::Episode
        )
        && clean_metadata_title(&media.title).is_some()
}

#[must_use]
pub(crate) fn default_series_episode(loaded_series: Option<&SeriesEpisodes>) -> (u32, u32) {
    let Some(series) = loaded_series else {
        return (1, 1);
    };
    if let Some(next) = next_unwatched(series) {
        return (next.season, next.episode);
    }
    let first_regular = series
        .seasons
        .iter()
        .flat_map(|season| season.episodes.iter())
        .filter(|episode| episode.season >= 1)
        .map(|episode| (episode.season, episode.episode))
        .min();
    first_regular.unwrap_or((1, 1))
}

fn default_season_episode(loaded_series: Option<&SeriesEpisodes>, season: u32) -> u32 {
    let Some(season_group) =
        loaded_series.and_then(|series| series.seasons.iter().find(|group| group.season == season))
    else {
        return 1;
    };
    let next_unwatched_episode = season_group
        .episodes
        .iter()
        .filter(|episode| !episode.watched)
        .map(|episode| episode.episode)
        .min();
    next_unwatched_episode
        .or_else(|| {
            season_group
                .episodes
                .iter()
                .map(|episode| episode.episode)
                .min()
        })
        .unwrap_or(1)
}

fn resolved_series_season_coords(
    media: &MediaRef,
    loaded_series: Option<&SeriesEpisodes>,
) -> Option<(u32, u32)> {
    if !matches!(media.kind, MediaKind::Series | MediaKind::Season) {
        return None;
    }
    let (season, episode) = tv_episode_coordinates(media);
    if episode.is_some() {
        return None;
    }
    if let Some(season) = season {
        return Some((season, default_season_episode(loaded_series, season)));
    }
    Some(default_series_episode(loaded_series))
}

#[must_use]
pub(crate) fn resolve_metadata_pack(
    media: &MediaRef,
    loaded_series: Option<&SeriesEpisodes>,
) -> Option<MediaRef> {
    media.play_target.as_ref()?;
    let (season, episode) = resolved_series_season_coords(media, loaded_series)?;
    let mut resolved = media.clone();
    resolved.episode_label = Some(episode_code(season, episode));
    Some(resolved)
}

fn resolved_episode_media(
    media: &MediaRef,
    raw_title: &str,
    season: u32,
    episode: u32,
) -> MediaRef {
    let mut resolved = media.clone();
    resolved.play_target = Some(raw_title.to_string());
    resolved.episode_label = Some(episode_code(season, episode));
    resolved
}

#[must_use]
pub(crate) fn resolve_metadata_media(
    media: &MediaRef,
    loaded_series: Option<&SeriesEpisodes>,
) -> Option<MediaRef> {
    if !metadata_title_resolvable(media) {
        return None;
    }
    let raw_title = clean_metadata_title(&media.title)?;
    let mut resolved = media.clone();
    resolved.play_target = Some(raw_title.to_string());
    if let Some((season, episode)) = resolved_series_season_coords(media, loaded_series) {
        resolved.episode_label = Some(episode_code(season, episode));
    }
    Some(resolved)
}

#[must_use]
pub(crate) fn resolve_metadata_episode(
    media: &MediaRef,
    season: u32,
    episode: u32,
) -> Option<MediaRef> {
    if !metadata_title_resolvable(media) {
        return None;
    }
    let raw_title = clean_metadata_title(&media.title)?;
    Some(resolved_episode_media(media, raw_title, season, episode))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::episode_service::{EpisodeView, SeasonEpisodes};
    use crate::services::{MediaKind, MediaRef};

    fn media(kind: MediaKind, title: &str, play_target: Option<&str>) -> MediaRef {
        MediaRef {
            id: "tmdb-test-1".to_string(),
            title: title.to_string(),
            kind,
            source_label: "Catalog".to_string(),
            play_target: play_target.map(ToString::to_string),
            ..MediaRef::default()
        }
    }

    fn episode(season: u32, episode: u32, watched: bool) -> EpisodeView {
        EpisodeView {
            season,
            episode,
            title: None,
            watched,
            image: None,
            runtime: None,
        }
    }

    fn series(seasons: Vec<SeasonEpisodes>) -> SeriesEpisodes {
        SeriesEpisodes {
            show_name: "Eshref Tek".to_string(),
            show_id: 1,
            poster_url: None,
            seasons,
        }
    }

    #[test]
    fn metadata_title_resolvable_accepts_only_targetless_metadata_titles() {
        for kind in [
            MediaKind::Movie,
            MediaKind::Series,
            MediaKind::Season,
            MediaKind::Episode,
        ] {
            assert!(
                metadata_title_resolvable(&media(kind, "Eshref Tek", None)),
                "targetless metadata {kind:?} with a clean title is resolvable"
            );
        }
        assert!(!metadata_title_resolvable(&media(
            MediaKind::Movie,
            "Sintel",
            Some("Sintel")
        )));
        assert!(!metadata_title_resolvable(&media(
            MediaKind::Movie,
            "   ",
            None
        )));
        assert!(!metadata_title_resolvable(&media(
            MediaKind::Series,
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
            None
        )));
        assert!(!metadata_title_resolvable(&media(
            MediaKind::Series,
            "https://example.com/watch?v=1",
            None
        )));
        for kind in [
            MediaKind::LocalVideo,
            MediaKind::LocalAudio,
            MediaKind::Generic,
            MediaKind::ExternalRef,
        ] {
            assert!(
                !metadata_title_resolvable(&media(kind, "Eshref Tek", None)),
                "{kind:?} is not a metadata title kind"
            );
        }
    }

    #[test]
    fn resolved_metadata_movie_preserves_raw_title_as_plain_target() {
        let original = media(MediaKind::Movie, "Blade Runner 2049", None);
        let resolved = resolve_metadata_media(&original, None).expect("metadata movie resolves");
        assert_eq!(resolved.title, "Blade Runner 2049");
        assert_eq!(
            resolved.play_target.as_deref(),
            Some("Blade Runner 2049"),
            "raw numeric qualifier is preserved as the plain-title target"
        );
        assert_eq!(resolved.episode_label, None);
        assert_eq!(
            original.play_target, None,
            "the selected metadata ref stays targetless"
        );
    }

    #[test]
    fn resolved_metadata_series_prefers_next_unwatched_then_first_regular_then_default() {
        let original = media(MediaKind::Series, "Eshref Tek", None);
        let loaded = series(vec![
            SeasonEpisodes {
                season: 1,
                episodes: vec![episode(1, 1, true), episode(1, 2, false)],
            },
            SeasonEpisodes {
                season: 2,
                episodes: vec![episode(2, 1, false)],
            },
        ]);
        let resolved = resolve_metadata_media(&original, Some(&loaded)).expect("series resolves");
        assert_eq!(
            resolved.episode_label.as_deref(),
            Some("S01E02"),
            "next_unwatched beats first regular"
        );
        assert_eq!(resolved.play_target.as_deref(), Some("Eshref Tek"));
        assert_eq!(
            default_series_episode(Some(&loaded)),
            (1, 2),
            "default helper exposes next_unwatched preference"
        );

        let all_watched = series(vec![
            SeasonEpisodes {
                season: 2,
                episodes: vec![episode(2, 1, true)],
            },
            SeasonEpisodes {
                season: 1,
                episodes: vec![episode(1, 1, true), episode(1, 2, true)],
            },
        ]);
        let resolved =
            resolve_metadata_media(&original, Some(&all_watched)).expect("series resolves");
        assert_eq!(
            resolved.episode_label.as_deref(),
            Some("S01E01"),
            "all watched falls back to the lowest regular episode"
        );
        assert_eq!(default_series_episode(Some(&all_watched)), (1, 1));

        let resolved = resolve_metadata_media(&original, None).expect("series resolves");
        assert_eq!(
            resolved.episode_label.as_deref(),
            Some("S01E01"),
            "no loaded list falls back to S01E01"
        );
        assert_eq!(default_series_episode(None), (1, 1));
    }

    #[test]
    fn explicit_episode_label_wins_and_episode_helper_keeps_raw_title() {
        let loaded = series(vec![SeasonEpisodes {
            season: 1,
            episodes: vec![episode(1, 2, false)],
        }]);
        let mut explicit = media(MediaKind::Series, "Blade Runner 2049", None);
        explicit.episode_label = Some("S03E04".to_string());
        let resolved = resolve_metadata_media(&explicit, Some(&loaded)).expect("series resolves");
        assert_eq!(resolved.episode_label.as_deref(), Some("S03E04"));
        assert_eq!(
            resolved.play_target.as_deref(),
            Some("Blade Runner 2049"),
            "episode token is not appended to the raw title"
        );

        let episode_media = resolve_metadata_episode(&explicit, 1, 2).expect("episode resolves");
        assert_eq!(episode_media.episode_label.as_deref(), Some("S01E02"));
        assert_eq!(
            episode_media.play_target.as_deref(),
            Some("Blade Runner 2049")
        );

        let mut season = media(MediaKind::Season, "Dark", None);
        season.episode_label = Some("S02".to_string());
        let resolved_season = resolve_metadata_media(&season, None).expect("season resolves");
        assert_eq!(
            resolved_season.episode_label.as_deref(),
            Some("S02E01"),
            "season-only metadata resolves an explicit episode"
        );
    }

    #[test]
    fn metadata_pack_resolver_fills_explicit_episode_and_keeps_magnet() {
        let magnet = "magnet:?xt=urn:btih:abc";
        let mut pack = media(MediaKind::Season, "The O.C.", Some(magnet));
        pack.episode_label = Some("S01".to_string());
        let loaded = series(vec![
            SeasonEpisodes {
                season: 1,
                episodes: vec![
                    episode(1, 1, true),
                    episode(1, 2, false),
                    episode(1, 3, false),
                ],
            },
            SeasonEpisodes {
                season: 2,
                episodes: vec![episode(2, 1, true)],
            },
        ]);
        let resolved = resolve_metadata_pack(&pack, Some(&loaded)).expect("pack resolves");
        assert_eq!(resolved.episode_label.as_deref(), Some("S01E02"));
        assert_eq!(resolved.play_target.as_deref(), Some(magnet));
        assert_eq!(resolved.kind, MediaKind::Season);
        assert_eq!(resolved.title, "The O.C.");

        let mut season_two = pack.clone();
        season_two.episode_label = Some("S02".to_string());
        let resolved =
            resolve_metadata_pack(&season_two, Some(&loaded)).expect("season 2 resolves");
        assert_eq!(resolved.episode_label.as_deref(), Some("S02E01"));
        assert_eq!(resolved.play_target.as_deref(), Some(magnet));

        let all_watched = series(vec![SeasonEpisodes {
            season: 1,
            episodes: vec![episode(1, 1, true), episode(1, 2, true)],
        }]);
        let resolved = resolve_metadata_pack(&pack, Some(&all_watched)).expect("pack resolves");
        assert_eq!(resolved.episode_label.as_deref(), Some("S01E01"));

        let resolved =
            resolve_metadata_pack(&pack, None).expect("pack resolves without loaded list");
        assert_eq!(resolved.episode_label.as_deref(), Some("S01E01"));

        let mut explicit = pack.clone();
        explicit.episode_label = Some("S01E02".to_string());
        assert!(resolve_metadata_pack(&explicit, Some(&loaded)).is_none());
        assert!(
            resolve_metadata_pack(&media(MediaKind::Season, "The O.C.", None), None).is_none(),
            "targetless media is not a target-bearing pack"
        );
    }

    #[test]
    fn metadata_pack_resolver_keeps_default_series_episode_for_unlabeled_series() {
        let magnet = "magnet:?xt=urn:btih:def";
        let pack = media(MediaKind::Series, "The O.C.", Some(magnet));
        let loaded = series(vec![SeasonEpisodes {
            season: 1,
            episodes: vec![episode(1, 1, true), episode(1, 2, false)],
        }]);
        let resolved = resolve_metadata_pack(&pack, Some(&loaded)).expect("series resolves");
        assert_eq!(resolved.episode_label.as_deref(), Some("S01E02"));
        assert_eq!(resolved.play_target.as_deref(), Some(magnet));
    }

    #[test]
    fn targetless_season_metadata_resolves_episode_within_that_season() {
        let mut season = media(MediaKind::Season, "Dark", None);
        season.episode_label = Some("S02".to_string());
        let loaded = series(vec![
            SeasonEpisodes {
                season: 1,
                episodes: vec![episode(1, 1, false)],
            },
            SeasonEpisodes {
                season: 2,
                episodes: vec![episode(2, 1, true), episode(2, 2, false)],
            },
        ]);
        let resolved = resolve_metadata_media(&season, Some(&loaded)).expect("season resolves");
        assert_eq!(resolved.episode_label.as_deref(), Some("S02E02"));
        assert_eq!(resolved.play_target.as_deref(), Some("Dark"));
    }
}
