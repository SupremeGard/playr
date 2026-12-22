use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::services::MediaRef;
use crate::services::display_title::clean_display_title;

use super::duplicates::local_path;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LocalEpisodeRef {
    pub media: MediaRef,
    pub season: u32,
    pub episode: u32,
    pub watched: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LocalSeasonGroup {
    pub season: u32,
    pub episodes: Vec<LocalEpisodeRef>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LocalSeriesGroup {
    pub title: String,
    pub seasons: Vec<LocalSeasonGroup>,
    pub episode_count: usize,
    pub watched_count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LocalLibraryEntry {
    Single(Box<MediaRef>),
    Series(Box<LocalSeriesGroup>),
}

fn series_display_title(media: &MediaRef) -> String {
    let path = Path::new(local_path(media));
    let stem = path
        .file_stem()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let parsed = playr::backend::release::parse(&stem);
    if parsed.episode.is_some() || parsed.season.is_some() {
        let cleaned = clean_display_title(&stem);
        let cleaned = cleaned.trim();
        let echoes_stem = cleaned.is_empty()
            || playr::backend::normalize(cleaned) == playr::backend::normalize(&stem);
        if !echoes_stem {
            return cleaned.to_string();
        }
    }
    if let Some(parent) = path.parent() {
        let parent_name = parent
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let parent_parsed = playr::backend::release::parse(&parent_name);
        if parent_parsed.season.is_some()
            && parent_parsed.episode.is_none()
            && let Some(grandparent_name) = parent
                .parent()
                .and_then(|dir| dir.file_name())
                .map(|name| name.to_string_lossy().into_owned())
        {
            let cleaned = clean_display_title(&grandparent_name);
            let cleaned = cleaned.trim();
            if !cleaned.is_empty() && cleaned.chars().any(char::is_alphanumeric) {
                return cleaned.to_string();
            }
        }
    }
    media.title.clone()
}

#[must_use]
pub(crate) fn group_local_library(
    items: &[MediaRef],
    watched_episodes: &BTreeMap<String, BTreeSet<(u32, u32)>>,
) -> Vec<LocalLibraryEntry> {
    let mut drafts: Vec<LocalEpisodeDraft> = Vec::new();
    let mut by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for media in items {
        let Some(info) = media
            .episode_label
            .as_deref()
            .map(playr::backend::release::parse)
        else {
            continue;
        };
        let (Some(season), Some(episode)) = (info.season, info.episode) else {
            continue;
        };
        let display = series_display_title(media);
        let key = playr::backend::normalize(&display);
        if key.is_empty() {
            continue;
        }
        by_key.entry(key.clone()).or_default().push(drafts.len());
        drafts.push(LocalEpisodeDraft {
            season,
            episode,
            display,
            media: media.clone(),
        });
    }

    let mut series_by_key: BTreeMap<String, LocalSeriesGroup> = BTreeMap::new();
    for (key, indices) in &by_key {
        if indices.len() >= 2 {
            series_by_key.insert(
                key.clone(),
                build_local_series(key, indices, &drafts, watched_episodes),
            );
        }
    }

    let mut emitted: BTreeSet<String> = BTreeSet::new();
    let mut entries = Vec::with_capacity(items.len());
    for media in items {
        let key = media
            .episode_label
            .as_deref()
            .map(playr::backend::release::parse)
            .and_then(|info| match (info.season, info.episode) {
                (Some(_), Some(_)) => Some(playr::backend::normalize(&series_display_title(media))),
                _ => None,
            });
        if let Some(key) = key
            && let Some(series) = series_by_key.get(&key)
        {
            if emitted.insert(key) {
                entries.push(LocalLibraryEntry::Series(Box::new(series.clone())));
            }
            continue;
        }
        entries.push(LocalLibraryEntry::Single(Box::new(media.clone())));
    }
    entries
}

struct LocalEpisodeDraft {
    season: u32,
    episode: u32,
    display: String,
    media: MediaRef,
}

fn build_local_series(
    key: &str,
    indices: &[usize],
    drafts: &[LocalEpisodeDraft],
    watched_episodes: &BTreeMap<String, BTreeSet<(u32, u32)>>,
) -> LocalSeriesGroup {
    let mut members: Vec<&LocalEpisodeDraft> =
        indices.iter().map(|index| &drafts[*index]).collect();
    members.sort_by_key(|draft| (draft.season, draft.episode));
    let display = members
        .iter()
        .map(|draft| draft.display.clone())
        .find(|title| !title.is_empty())
        .unwrap_or_default();
    let mut seasons: Vec<LocalSeasonGroup> = Vec::new();
    let mut watched_count = 0_usize;
    for draft in members {
        let watched = watched_episodes
            .get(key)
            .is_some_and(|coords| coords.contains(&(draft.season, draft.episode)))
            || watched_episodes
                .get(&playr::backend::normalize(&draft.media.title))
                .is_some_and(|coords| coords.contains(&(draft.season, draft.episode)));
        if watched {
            watched_count += 1;
        }
        let episode_ref = LocalEpisodeRef {
            media: draft.media.clone(),
            season: draft.season,
            episode: draft.episode,
            watched,
        };
        match seasons.last_mut() {
            Some(current) if current.season == draft.season => {
                current.episodes.push(episode_ref);
            }
            _ => seasons.push(LocalSeasonGroup {
                season: draft.season,
                episodes: vec![episode_ref],
            }),
        }
    }
    LocalSeriesGroup {
        title: display,
        seasons,
        episode_count: indices.len(),
        watched_count,
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::{LocalLibraryEntry, group_local_library};
    use crate::services::{MediaKind, MediaRef};

    fn dup_ref(
        path: &str,
        title: &str,
        year: Option<i64>,
        kind: MediaKind,
        added_at: Option<SystemTime>,
    ) -> MediaRef {
        MediaRef {
            id: path.to_string(),
            title: title.to_string(),
            year,
            kind,
            source_label: "Local Library".to_string(),
            play_target: Some(path.to_string()),
            added_at,
            ..MediaRef::default()
        }
    }

    fn local_episode_ref(path: &str, title: &str, label: &str) -> MediaRef {
        MediaRef {
            id: path.to_string(),
            title: title.to_string(),
            kind: MediaKind::Episode,
            source_label: "Local Library".to_string(),
            episode_label: Some(label.to_string()),
            play_target: Some(path.to_string()),
            ..MediaRef::default()
        }
    }

    #[test]
    fn issue63_grouping_orders_seasons_episodes_and_specials_first() {
        use std::collections::{BTreeMap, BTreeSet};
        let items = vec![
            local_episode_ref("/lib/Show.S02E01.mkv", "Show", "S02E01"),
            local_episode_ref("/lib/Show.S01E02.mkv", "Show", "S01E02"),
            local_episode_ref("/lib/Show.S01E01.mkv", "Show", "S01E01"),
            local_episode_ref("/lib/Show.S00E01.mkv", "Show", "S00E01"),
            dup_ref(
                "/lib/Solo (2020).mkv",
                "Solo",
                Some(2020),
                MediaKind::LocalVideo,
                None,
            ),
            local_episode_ref("/lib/One S05E01.mkv", "One", "S05E01"),
        ];
        let watched: BTreeMap<String, BTreeSet<(u32, u32)>> = BTreeMap::from([(
            playr::backend::normalize("Show"),
            BTreeSet::from([(1_u32, 1_u32)]),
        )]);
        let entries = group_local_library(&items, &watched);
        assert_eq!(entries.len(), 3, "series + movie + lone episode");
        let LocalLibraryEntry::Series(series) = &entries[0] else {
            panic!("first entry groups the Show files");
        };
        assert_eq!(series.title, "Show");
        assert_eq!(series.episode_count, 4);
        assert_eq!(series.watched_count, 1);
        let coords: Vec<Vec<(u32, u32, bool)>> = series
            .seasons
            .iter()
            .map(|season| {
                season
                    .episodes
                    .iter()
                    .map(|ep| (ep.season, ep.episode, ep.watched))
                    .collect()
            })
            .collect();
        assert_eq!(
            coords,
            [
                vec![(0, 1, false)],
                vec![(1, 1, true), (1, 2, false)],
                vec![(2, 1, false)],
            ],
            "season 0 specials first, then ascending (mirrors episode_service)"
        );
        assert!(matches!(&entries[1], LocalLibraryEntry::Single(m) if m.title == "Solo"));
        assert!(matches!(&entries[2], LocalLibraryEntry::Single(m) if m.title == "One"));
    }

    #[test]
    fn issue63_grouping_keys_series_by_filename_when_nfo_titles_are_episode_names() {
        let items = vec![
            local_episode_ref("/lib/Show.S01E02.mkv", "The Fire", "S01E02"),
            local_episode_ref("/lib/Show.S01E01.mkv", "Pilot", "S01E01"),
        ];
        let entries = group_local_library(&items, &std::collections::BTreeMap::new());
        assert_eq!(
            entries.len(),
            1,
            "episode-name titles still group by series"
        );
        let LocalLibraryEntry::Series(series) = &entries[0] else {
            panic!("expected one series group");
        };
        assert_eq!(
            series.title, "Show",
            "display title from the filename parse"
        );
        let titles: Vec<&str> = series.seasons[0]
            .episodes
            .iter()
            .map(|ep| ep.media.title.as_str())
            .collect();
        assert_eq!(titles, ["Pilot", "The Fire"], "episode order, titles kept");
    }

    #[test]
    fn issue63_grouping_preserves_punctuated_series_titles() {
        use std::collections::{BTreeMap, BTreeSet};
        let items = vec![
            local_episode_ref(
                "/lib/The.O.C.S01E01.1080p.WEB-DL.x264-GRP.mkv",
                "Pilot",
                "S01E01",
            ),
            local_episode_ref(
                "/lib/The.O.C.S01E02.1080p.WEB-DL.x264-GRP.mkv",
                "The Model Home",
                "S01E02",
            ),
            local_episode_ref(
                "/lib/Spider-Man.No.Way.Home.S01E01.1080p.BluRay.x265-GRP.mkv",
                "Pilot",
                "S01E01",
            ),
            local_episode_ref(
                "/lib/Spider-Man.No.Way.Home.S01E02.1080p.BluRay.x265-GRP.mkv",
                "Part Two",
                "S01E02",
            ),
        ];
        let watched: BTreeMap<String, BTreeSet<(u32, u32)>> = BTreeMap::from([(
            playr::backend::normalize("The O.C."),
            BTreeSet::from([(1_u32, 1_u32)]),
        )]);
        let entries = group_local_library(&items, &watched);
        let series: Vec<_> = entries
            .iter()
            .map(|entry| match entry {
                LocalLibraryEntry::Series(group) => group.as_ref(),
                LocalLibraryEntry::Single(media) => panic!("unexpected single: {}", media.title),
            })
            .collect();
        assert_eq!(series.len(), 2, "two punctuated series groups");
        assert_eq!(series[0].title, "The O.C.");
        assert_eq!(series[0].episode_count, 2);
        assert_eq!(
            series[0].watched_count, 1,
            "clean history title marks the watched episode"
        );
        assert_eq!(series[1].title, "Spider-Man No Way Home");
        assert_eq!(series[1].episode_count, 2);
    }

    #[test]
    fn issue63_grouping_uses_punctuated_grandparent_for_season_folders() {
        let items = vec![
            local_episode_ref("/lib/The O.C./Season 1/01.mkv", "Pilot", "S01E01"),
            local_episode_ref("/lib/The O.C./Season 1/02.mkv", "Episode Two", "S01E02"),
        ];
        let entries = group_local_library(&items, &std::collections::BTreeMap::new());
        let LocalLibraryEntry::Series(series) = &entries[0] else {
            panic!("expected one series group");
        };
        assert_eq!(series.title, "The O.C.");
    }

    #[test]
    fn issue63_grouping_leaves_season_packs_and_lone_episodes_flat() {
        let mut pack = local_episode_ref("/lib/Show.S01.mkv", "Show", "S01");
        pack.kind = MediaKind::Season;
        let items = vec![
            pack,
            local_episode_ref("/lib/Show.S01E01.mkv", "Show", "S01E01"),
        ];
        let entries = group_local_library(&items, &std::collections::BTreeMap::new());
        assert_eq!(
            entries.len(),
            2,
            "a season-only pack plus one episode never manufacture a series"
        );
        assert!(
            entries
                .iter()
                .all(|entry| matches!(entry, LocalLibraryEntry::Single(_)))
        );
    }
}
