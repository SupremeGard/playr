//! Local series grouping of episode files into seasons and shows.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::vistora::services::MediaRef;

use super::duplicates::local_path;

/// One episode inside a [`LocalSeriesGroup`] (issue #63): the local
/// ref plus its parsed coordinates and watched mark.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LocalEpisodeRef {
    /// The local library ref for this episode file (cloned; grouping
    /// never mutates the caller's refs).
    pub media: MediaRef,
    /// Season number (0 is specials, sorting first like
    /// `episode_service::group_episodes`).
    pub season: u32,
    /// Episode number within the season.
    pub episode: u32,
    /// Whether history marks this exact `(season, episode)` of the
    /// series completed (see [`group_local_library`]).
    pub watched: bool,
}

/// All local episodes of one season, ascending by episode number.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LocalSeasonGroup {
    /// Season number. Season `0` is specials and sorts first.
    pub season: u32,
    /// Episodes of this season, ascending by episode number.
    pub episodes: Vec<LocalEpisodeRef>,
}

/// A local series found by grouping (issue #63): one series title's
/// episode files, seasons ascending, episodes ascending within.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LocalSeriesGroup {
    /// Display series title (filename clean title, season-folder
    /// series folder, or the first member's ref title — see
    /// `series_display_title`).
    pub title: String,
    /// Seasons in ascending order (season `0`, specials, first).
    pub seasons: Vec<LocalSeasonGroup>,
    /// Total episode files in the group.
    pub episode_count: usize,
    /// Episodes marked watched.
    pub watched_count: usize,
}

/// One row of the grouped local library (issue #63): either a single
/// ref rendered flat (movies, season packs, lone episodes) or a whole
/// local series rendered as seasons of episodes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LocalLibraryEntry {
    /// A ref that stays flat, exactly as the ungrouped grid showed it
    /// (boxed: refs are large, see the Series arm).
    Single(Box<MediaRef>),
    /// Two or more episode files of one series, grouped (boxed: the
    /// group is far larger than a single ref).
    Series(Box<LocalSeriesGroup>),
}

/// The series display title for one local ref (issue #63): the
/// release clean title of the file stem when the stem itself parses
/// an episode/season (`Show.S01E02.mkv` → `Show` — this is what keeps
/// files whose NFO `<title>` is an episode name grouping under their
/// series); else the grandparent folder's clean title when the parent
/// folder is a season folder (`Show/Season 1/01.mkv` → `Show`); else
/// the ref's own title. A clean title that merely echoes the stem
/// (e.g. a file named only `S01E02.mkv`) is not a series name. Pure.
fn series_display_title(media: &MediaRef) -> String {
    let path = Path::new(local_path(media));
    let stem = path
        .file_stem()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let meaningful = |cleaned: &str, source: &str| -> Option<String> {
        let cleaned = cleaned.trim();
        if cleaned.is_empty() || crate::util::normalize(cleaned) == crate::util::normalize(source) {
            None
        } else {
            Some(cleaned.to_string())
        }
    };
    let parsed = crate::release::parse(&stem);
    if parsed.episode.is_some() || parsed.season.is_some() {
        if let Some(title) = meaningful(&parsed.clean_title, &stem) {
            return title;
        }
    }
    if let Some(parent) = path.parent() {
        let parent_name = parent
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let parent_parsed = crate::release::parse(&parent_name);
        if parent_parsed.season.is_some() && parent_parsed.episode.is_none() {
            if let Some(grandparent_name) = parent
                .parent()
                .and_then(|dir| dir.file_name())
                .map(|name| name.to_string_lossy().into_owned())
            {
                let cleaned = crate::release::parse(&grandparent_name).clean_title;
                if let Some(title) = meaningful(&cleaned, &grandparent_name) {
                    return title;
                }
            }
        }
    }
    media.title.clone()
}

/// Group local episode refs into series → seasons → episodes for the
/// Library view (issue #63), mirroring `episode_service::group_episodes`
/// ordering: seasons ascending (season `0` specials first), episodes
/// ascending within a season, duplicate coordinates keeping their
/// relative (stable-sort) input order.
///
/// Only refs whose `episode_label` parses to both a season and an
/// episode are candidates, and a candidate set becomes a
/// [`LocalLibraryEntry::Series`] only with at least two episode
/// files — lone episodes, season packs (`Sxx` label only) and movies
/// stay [`LocalLibraryEntry::Single`] in their original position, so
/// filename-only libraries keep their flat membership/order. The
/// series key is the normalized `series_display_title`, so
/// `Show.S01E01.mkv` files group together even when an episode NFO
/// `<title>` names each episode instead of the series.
///
/// `watched_episodes` maps `util::normalize`d series title → completed
/// `(season, episode)` coordinates (build it from history with
/// `history_service::completed_episode_coords`); an episode also
/// counts as watched when its own ref title's normalized form carries
/// the coordinate (episode-title history rows). Entries emit in
/// first-appearance order: a series appears where its first member
/// sat in `items`. Pure: reads only the refs and map passed in.
#[must_use]
pub(crate) fn group_local_library(
    items: &[MediaRef],
    watched_episodes: &BTreeMap<String, BTreeSet<(u32, u32)>>,
) -> Vec<LocalLibraryEntry> {
    let mut drafts: Vec<LocalEpisodeDraft> = Vec::new();
    let mut by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for media in items {
        let Some(info) = media.episode_label.as_deref().map(crate::release::parse) else {
            continue;
        };
        let (Some(season), Some(episode)) = (info.season, info.episode) else {
            continue;
        };
        let display = series_display_title(media);
        let key = crate::util::normalize(&display);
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

    // Only keys with at least two episode files form a series.
    let mut series_by_key: BTreeMap<String, LocalSeriesGroup> = BTreeMap::new();
    for (key, indices) in &by_key {
        if indices.len() >= 2 {
            series_by_key.insert(
                key.clone(),
                build_local_series(key, indices, &drafts, watched_episodes),
            );
        }
    }

    // Emit in first-appearance order: a series takes its first
    // member's slot; later members are absorbed into it.
    let mut emitted: BTreeSet<String> = BTreeSet::new();
    let mut entries = Vec::with_capacity(items.len());
    for media in items {
        let key = media
            .episode_label
            .as_deref()
            .map(crate::release::parse)
            .and_then(|info| match (info.season, info.episode) {
                (Some(_), Some(_)) => Some(crate::util::normalize(&series_display_title(media))),
                _ => None,
            });
        if let Some(key) = key {
            if let Some(series) = series_by_key.get(&key) {
                if emitted.insert(key) {
                    entries.push(LocalLibraryEntry::Series(Box::new(series.clone())));
                }
                continue;
            }
        }
        entries.push(LocalLibraryEntry::Single(Box::new(media.clone())));
    }
    entries
}

/// Working record for one grouping candidate (issue #63).
struct LocalEpisodeDraft {
    season: u32,
    episode: u32,
    display: String,
    media: MediaRef,
}

/// Assemble one [`LocalSeriesGroup`] from a key's candidate drafts
/// (issue #63): stable coordinate sort (mirroring
/// `episode_service::group_episodes`), season bucketing, watched
/// marks from `watched_episodes` by series key or the episode ref's
/// own normalized title. Pure.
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
                .get(&crate::util::normalize(&draft.media.title))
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

    use super::{group_local_library, LocalLibraryEntry};
    use crate::vistora::services::{MediaKind, MediaRef};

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
            crate::util::normalize("Show"),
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
        assert!(entries
            .iter()
            .all(|entry| matches!(entry, LocalLibraryEntry::Single(_))));
    }
}
