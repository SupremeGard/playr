//! TV episode lists for the series details page, over `crate::tvmaze`.
//!
//! The loaders are network work (one title search, then the episode list,
//! which `crate::tvmaze::episodes` serves from its on-disk cache when
//! fresh): blocking — call them from a background executor, never from
//! `render`. The grouping, watched marking, season labelling and
//! next-unwatched selection/counting are pure and are unit-tested without
//! network.
//!
//! Watched state is the caller's to supply as `(season, episode)` pairs
//! (derived from watch history); this layer only matches coordinates, it
//! does not read the history file itself.

use super::super::ProfileContext;
use super::super::error::{Result, ServiceError};
use crate::tvmaze::{EpisodeInfo, episodes, next_after, search_show};
use crate::vistora::services::artwork_service;

/// One episode as the details page renders it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EpisodeView {
    /// Season number. Season `0` is specials.
    pub season: u32,
    /// Episode number within the season.
    pub episode: u32,
    /// Episode title as TVMaze spells it, when TVMaze gives one.
    pub title: Option<String>,
    /// Whether this `(season, episode)` was in the caller's watched list.
    pub watched: bool,
    /// Episode still URL (TVMaze `image.medium`, else `original`), when
    /// the episode has artwork. This stays a remote URL here: the
    /// details page resolves it through `artwork_service::cached` (the
    /// moderated disk cache) and only ever renders the local file.
    pub image: Option<String>,
    /// Runtime in minutes, when TVMaze gives one.
    pub runtime: Option<u32>,
}

/// All episodes of one season, in episode order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SeasonEpisodes {
    /// Season number. Season `0` is specials and sorts first.
    pub season: u32,
    /// Episodes of this season, ascending by episode number.
    pub episodes: Vec<EpisodeView>,
}

/// A show's full episode list, grouped by season.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SeriesEpisodes {
    /// Show name as TVMaze spells it (not necessarily the searched title).
    pub show_name: String,
    /// TVMaze show id, for follow-up episode lookups.
    pub show_id: u64,
    /// Poster image URL from TVMaze, when the show has artwork.
    pub poster_url: Option<String>,
    /// Seasons in ascending order (season `0`, specials, first when present).
    pub seasons: Vec<SeasonEpisodes>,
}

/// The next unwatched episode of a series, as selected by
/// [`next_unwatched`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NextEpisode {
    /// Season number of the episode. Season `0` is specials, returned only
    /// under the fallback rule documented on [`next_unwatched`].
    pub season: u32,
    /// Episode number within the season.
    pub episode: u32,
    /// Episode title as TVMaze spells it, when TVMaze gives one; cloned
    /// through from the originating [`EpisodeView`].
    pub title: Option<String>,
}

/// Load the episode list for the show titled `title` (blocking — background
/// executor only).
///
/// The show is resolved with `crate::tvmaze::search_show`, then its episodes
/// are fetched and grouped by season in ascending order. Each episode is
/// marked watched when its `(season, episode)` coordinate is a member of
/// `watched`. Episode stills are warmed into the artwork disk cache
/// (see `warm_episode_artwork`) before returning, so the details page
/// renders thumbnails from the local cache only.
///
/// # Errors
///
/// * `ServiceError::NotFound("No TVMaze match for ...")` when TVMaze
///   has no valid show for `title` (a blank title included) — kept
///   distinct from transport/JSON failures, which propagate as
///   `ServiceError::External` holding their text so the details page
///   can tell "unknown show" apart from "could not reach TVMaze".
/// * The propagated TVMaze error text (as `ServiceError::External`)
///   when the search request or the episode fetch fails.
pub(crate) fn load_episodes(
    ctx: &ProfileContext,
    title: &str,
    watched: &[(u32, u32)],
) -> Result<SeriesEpisodes> {
    let show = search_show(title)
        .map_err(|error| ServiceError::External(error.to_string()))?
        .ok_or_else(|| ServiceError::NotFound(format!("No TVMaze match for \"{title}\"")))?;
    let infos = episodes(show.id).map_err(|error| ServiceError::External(error.to_string()))?;
    warm_episode_artwork(ctx, &infos);
    Ok(SeriesEpisodes {
        show_name: show.name,
        show_id: show.id,
        poster_url: show.image,
        seasons: group_episodes(&infos, watched),
    })
}

/// Warm the artwork disk cache for every episode still in `infos`
/// (issue #24), so the details page can render thumbnails from
/// `artwork_service::cached` without any blocking work in `render`.
///
/// Blocking network + filesystem work, exactly like [`load_episodes`]
/// itself — only call it from that loader's background-executor
/// context, never from the UI thread. Every URL goes through
/// `artwork_service::fetch`, the one moderated write path: the SSRF
/// guard and (when configured) the NSFW image verdict run before any
/// bytes are downloaded or cached, so a blocked/refused still is
/// simply absent from the cache and the row renders without a
/// thumbnail. Cache hits are a single stat, so repeat loads of a
/// series cost no network. Results are discarded on purpose:
/// [`EpisodeView::image`] keeps the remote URL and the render seam
/// re-resolves it to the cached local path.
fn warm_episode_artwork(ctx: &ProfileContext, infos: &[EpisodeInfo]) {
    for info in infos {
        if let Some(image) = &info.image {
            let _ = artwork_service::fetch(ctx, image);
        }
    }
}

/// Cached still paths for a loaded series, keyed by
/// `(season, episode)` (issue #82): resolves every episode image
/// through `artwork_service::cached` once, at load completion, so
/// the Details render path never stats the artwork cache. Call it
/// from the same background context as [`load_episodes`] (whose
/// warming fetch has just populated the cache); episodes with no
/// image or no cache hit are absent, preserving the page's
/// gradient-tile fallback for blocked/never-fetched stills.
pub(crate) fn cached_episode_thumbnails(
    series: &SeriesEpisodes,
) -> std::collections::HashMap<(u32, u32), std::path::PathBuf> {
    let mut thumbnails = std::collections::HashMap::new();
    for season in &series.seasons {
        for episode in &season.episodes {
            if let Some(path) = episode.image.as_deref().and_then(artwork_service::cached) {
                thumbnails.insert((episode.season, episode.episode), path);
            }
        }
    }
    thumbnails
}

/// Poster image URL for the show titled `title`, from TVMaze (keyless).
///
/// Blocking network work — call from a background executor. `None` when
/// TVMaze has no match or the show has no artwork.
///
/// `Option` is deliberate here (issue #86 audit): this is one step of
/// a poster-enrichment fallback chain (TMDB, then this, then
/// Wikipedia), so no match, no artwork, and a transport failure all
/// mean the same thing to the only caller — try the next source.
/// There is no user action that distinguishes them, and the
/// sibling loaders above propagate the same failure as a typed
/// `ServiceError::External` for callers that can act on it.
#[must_use]
pub(crate) fn show_poster_url(title: &str) -> Option<String> {
    search_show(title)
        .ok()
        .flatten()
        .and_then(|show| show.image)
}

/// The episode after `(season, episode)` for the show titled `title`,
/// resolved against the real TVMaze episode list (blocking — background
/// executor only).
///
/// This composes `search_show` + `episodes` + `next_after` directly rather
/// than calling `crate::tvmaze::next_for_title`, because `next_for_title`
/// folds "no such show" and "at/after the final episode" into the same
/// `Ok(None)` (see its docs in `crate::tvmaze`). Keeping them apart lets a
/// caller tell "unknown/unreachable" (the `Err` above) from a confident
/// `Ok(None)` ("series finished"). (This is also the composition the CLI
/// `--next` path uses.) `Ok(None)` here therefore means only: the show
/// exists, and `(season, episode)` is at or after its last listed episode.
///
/// `ctx` is threaded for signature consistency with [`load_episodes`]
/// (issue #85 S6); this lookup itself reads no profile state — it is
/// keyless TVMaze only and warms no artwork, so the context is
/// currently unused here.
///
/// # Errors
///
/// * `ServiceError::NotFound("No TVMaze match for ...")` when TVMaze
///   has no valid show for `title`, distinguished from transport
///   failures as in [`load_episodes`].
/// * The propagated TVMaze error text (as `ServiceError::External`)
///   when the search request or the episode fetch fails.
pub(crate) fn next_episode(
    _ctx: &ProfileContext,
    title: &str,
    season: u32,
    episode: u32,
) -> Result<Option<(u32, u32)>> {
    let show = search_show(title)
        .map_err(|error| ServiceError::External(error.to_string()))?
        .ok_or_else(|| ServiceError::NotFound(format!("No TVMaze match for \"{title}\"")))?;
    let infos = episodes(show.id).map_err(|error| ServiceError::External(error.to_string()))?;
    Ok(next_after(&infos, season, episode))
}

/// Verified `(next, prev)` neighbours of a `(season, episode)`
/// coordinate, as returned by [`episode_neighbors`].
pub(crate) type NeighborEpisodes = (Option<(u32, u32)>, Option<(u32, u32)>);

/// Both verified neighbours of `(season, episode)` for the show titled
/// `title`, resolved against the real TVMaze episode list in one fetch
/// (blocking — background executor only). `(next, prev)`: each is
/// `None` when no listed episode exists on that side.
///
/// `ctx` is threaded for signature consistency with [`load_episodes`]
/// (issue #85 S6); this lookup itself reads no profile state — it is
/// keyless TVMaze only and warms no artwork, so the context is
/// currently unused here.
///
/// # Errors
///
/// * `ServiceError::NotFound("No TVMaze match for ...")` when TVMaze
///   has no valid show for `title` (a blank title included), as in
///   [`next_episode`].
/// * The propagated TVMaze error text (as `ServiceError::External`)
///   when the search request or the episode fetch fails.
pub(crate) fn episode_neighbors(
    _ctx: &ProfileContext,
    title: &str,
    season: u32,
    episode: u32,
) -> Result<NeighborEpisodes> {
    let show = search_show(title)
        .map_err(|error| ServiceError::External(error.to_string()))?
        .ok_or_else(|| ServiceError::NotFound(format!("No TVMaze match for \"{title}\"")))?;
    let infos = episodes(show.id).map_err(|error| ServiceError::External(error.to_string()))?;
    let next = next_after(&infos, season, episode);
    let prev = infos
        .iter()
        .map(|info| (info.season, info.episode))
        .filter(|candidate| *candidate < (season, episode))
        .max();
    Ok((next, prev))
}

/// The episode after `(season, episode)` in an already-loaded verified
/// TVMaze list (issue #25 autoplay seam). Pure: no network, no I/O.
///
/// Returns the smallest listed `(s, e)` strictly greater
/// (lexicographically) than the input — same-season next, season
/// rollover, or the next listed episode after a numbering gap — and
/// `None` at/past the final listed episode. Verified-list only (the
/// same rule CLI `--next` follows since issue #52): this never invents
/// `S/E+1`, so `None` confidently means "no verified next" and the
/// caller stops.
/// Season `0` (specials) sorts before season `1`, so a special never
/// follows a regular episode here (the specials deferral
/// [`next_unwatched`] also applies), while after a special the next
/// listed episode follows normally. Input order does not matter.
#[must_use]
pub(crate) fn next_after_episode(
    series: &SeriesEpisodes,
    season: u32,
    episode: u32,
) -> Option<(u32, u32)> {
    series
        .seasons
        .iter()
        .flat_map(|season_group| season_group.episodes.iter())
        .map(|episode_view| (episode_view.season, episode_view.episode))
        .filter(|candidate| *candidate > (season, episode))
        .min()
}

/// The episode before `(season, episode)` in an already-loaded verified
/// TVMaze list (issue #36 Prev seam). Pure: no network, no I/O.
///
/// Mirror of [`next_after_episode`]: returns the largest listed
/// `(s, e)` strictly smaller (lexicographically) than the input —
/// same-season previous, rollover back to the previous season's last
/// listed episode, or the previous listed episode before a numbering
/// gap — and `None` at/before the first listed episode. Verified-list
/// only: never invents `S/E-1`. Season `0` (specials) sorts before
/// season `1`, exactly as in [`next_after_episode`], so the prev of
/// `S01E01` is the last special when specials are listed. Input order
/// does not matter.
#[must_use]
pub(crate) fn prev_before_episode(
    series: &SeriesEpisodes,
    season: u32,
    episode: u32,
) -> Option<(u32, u32)> {
    series
        .seasons
        .iter()
        .flat_map(|season_group| season_group.episodes.iter())
        .map(|episode_view| (episode_view.season, episode_view.episode))
        .filter(|candidate| *candidate < (season, episode))
        .max()
}

/// Display label for a season heading: `"Specials"` for season `0`,
/// `"Season N"` otherwise.
#[must_use]
pub(crate) fn season_label(season: u32) -> String {
    if season == 0 {
        "Specials".to_string()
    } else {
        format!("Season {season}")
    }
}

/// The first unwatched episode of `series` in `(season, episode)` ascending
/// order, or `None` when every episode is watched (or there are none).
/// Pure: no network, no I/O.
///
/// Ordering does not rely on the input being sorted: episode references are
/// collected from all seasons and sorted by `(season, episode)` before the
/// selection below, so the result is independent of season/episode storage
/// order (stable for duplicate coordinates).
///
/// Specials rule (season `0`): only episodes with `season >= 1` are
/// considered for next-up initially — an unwatched special never pre-empts
/// an unwatched regular episode, even though season `0` sorts first. Only
/// when there is no unwatched `season >= 1` episode at all (either the
/// series has only specials, or every regular episode is watched) does the
/// selection fall back to the first unwatched season-`0` episode in
/// `(season, episode)` order. If no such episode exists either, the result
/// is `None`.
///
/// The returned [`NextEpisode`] clones the originating episode's title
/// (`None` passes through as `None`).
#[must_use]
pub(crate) fn next_unwatched(series: &SeriesEpisodes) -> Option<NextEpisode> {
    let mut unwatched: Vec<&EpisodeView> = series
        .seasons
        .iter()
        .flat_map(|season| season.episodes.iter())
        .filter(|episode| !episode.watched)
        .collect();
    unwatched.sort_by_key(|episode| (episode.season, episode.episode));
    let next = unwatched
        .iter()
        .find(|episode| episode.season >= 1)
        .or_else(|| unwatched.first())?;
    Some(NextEpisode {
        season: next.season,
        episode: next.episode,
        title: next.title.clone(),
    })
}

/// Watched/total counts for one season.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SeasonProgress {
    /// Season number. Season `0` is specials.
    pub season: u32,
    /// Episodes with `watched == true`.
    pub watched: usize,
    /// All episodes in the season.
    pub total: usize,
}

impl SeasonProgress {
    /// Episodes in this season not yet watched (`total - watched`).
    #[must_use]
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "used only by this module's unit tests")
    )]
    pub const fn unwatched(self) -> usize {
        self.total - self.watched
    }
}

/// Watched/total counts for a whole series: per season plus overall.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
pub(crate) struct SeriesProgress {
    /// Per-season counts, in the series' stored season order.
    pub seasons: Vec<SeasonProgress>,
    /// Watched episodes across all seasons.
    pub watched: usize,
    /// All episodes across all seasons.
    pub total: usize,
}

/// Watched/total for one season. Pure: no network, no I/O.
///
/// Reads the per-episode `watched` flags (already derived from the
/// caller's watched set when the series was grouped), so this is the
/// single counting core behind [`series_progress`] and
/// [`unwatched_count`]. Season `0` (specials) counts like any other
/// season — unlike [`next_unwatched`], no specials deprioritisation
/// applies; only numbered season-`0` episodes exist at this layer
/// (TVMaze parsing skips unnumbered specials).
#[must_use]
pub(crate) fn season_progress(season: &SeasonEpisodes) -> SeasonProgress {
    SeasonProgress {
        season: season.season,
        watched: season
            .episodes
            .iter()
            .filter(|episode| episode.watched)
            .count(),
        total: season.episodes.len(),
    }
}

/// Per-season and overall watched/total for `series`. Pure: no network,
/// no I/O. See [`season_progress`] for the counting and specials rules.
#[must_use]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
pub(crate) fn series_progress(series: &SeriesEpisodes) -> SeriesProgress {
    let seasons: Vec<SeasonProgress> = series.seasons.iter().map(season_progress).collect();
    SeriesProgress {
        watched: seasons.iter().map(|p| p.watched).sum(),
        total: seasons.iter().map(|p| p.total).sum(),
        seasons,
    }
}

/// Number of unwatched episodes in `series`, across all seasons including
/// season `0` (specials). Pure: no network, no I/O.
///
/// Unlike [`next_unwatched`], this count applies no specials rule: every
/// episode with `watched == false` counts, season `0` included. An empty
/// series (or one with every episode watched) counts as `0`. Delegates to
/// [`season_progress`] so there is exactly one counting implementation.
#[must_use]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
pub(crate) fn unwatched_count(series: &SeriesEpisodes) -> usize {
    series
        .seasons
        .iter()
        .map(|s| season_progress(s).unwatched())
        .sum()
}

/// Group `infos` by season, ascending within and across seasons, marking
/// watched episodes from `watched`. The input need not be sorted; duplicate
/// coordinates keep their relative (stable-sort) order. Empty input yields
/// an empty list. Pure: no network, no I/O.
#[must_use]
fn group_episodes(infos: &[EpisodeInfo], watched: &[(u32, u32)]) -> Vec<SeasonEpisodes> {
    let mut views: Vec<EpisodeView> = infos
        .iter()
        .map(|info| EpisodeView {
            season: info.season,
            episode: info.episode,
            title: info.name.clone(),
            watched: false,
            image: info.image.clone(),
            runtime: info.runtime,
        })
        .collect();
    views.sort_by_key(|view| (view.season, view.episode));
    mark_watched(&mut views, watched);

    let mut seasons: Vec<SeasonEpisodes> = Vec::new();
    for view in views {
        let season = view.season;
        match seasons.last_mut() {
            Some(current) if current.season == season => current.episodes.push(view),
            _ => seasons.push(SeasonEpisodes {
                season,
                episodes: vec![view],
            }),
        }
    }
    seasons
}

/// Set each view's `watched` flag by membership of its `(season, episode)`
/// coordinate in `watched` (views not listed are cleared, so re-marking is
/// idempotent). Pure.
fn mark_watched(views: &mut [EpisodeView], watched: &[(u32, u32)]) {
    for view in views.iter_mut() {
        view.watched = watched.contains(&(view.season, view.episode));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(season: u32, episode: u32, name: Option<&str>) -> EpisodeInfo {
        EpisodeInfo {
            season,
            episode,
            name: name.map(str::to_string),
            image: None,
            runtime: None,
            airdate: None,
        }
    }

    fn info_art(
        season: u32,
        episode: u32,
        name: Option<&str>,
        image: Option<&str>,
        runtime: Option<u32>,
    ) -> EpisodeInfo {
        EpisodeInfo {
            season,
            episode,
            name: name.map(str::to_string),
            image: image.map(str::to_string),
            runtime,
            airdate: None,
        }
    }

    fn view(season: u32, episode: u32, title: Option<&str>, watched: bool) -> EpisodeView {
        EpisodeView {
            season,
            episode,
            title: title.map(str::to_string),
            watched,
            image: None,
            runtime: None,
        }
    }

    fn view_art(
        season: u32,
        episode: u32,
        title: Option<&str>,
        watched: bool,
        image: Option<&str>,
        runtime: Option<u32>,
    ) -> EpisodeView {
        EpisodeView {
            season,
            episode,
            title: title.map(str::to_string),
            watched,
            image: image.map(str::to_string),
            runtime,
        }
    }

    fn season_group(season: u32, episodes: Vec<EpisodeView>) -> SeasonEpisodes {
        SeasonEpisodes { season, episodes }
    }

    fn series(seasons: Vec<SeasonEpisodes>) -> SeriesEpisodes {
        SeriesEpisodes {
            show_name: "Show".to_string(),
            show_id: 42,
            poster_url: None,
            seasons,
        }
    }

    fn next(season: u32, episode: u32, title: Option<&str>) -> NextEpisode {
        NextEpisode {
            season,
            episode,
            title: title.map(str::to_string),
        }
    }

    #[test]
    fn groups_unsorted_input_by_season_in_order() {
        let infos = vec![
            info(2, 1, Some("Back")),
            info(1, 2, Some("The Fire")),
            info(1, 1, Some("Pilot")),
            info(2, 2, None),
            info(0, 1, Some("Special")),
        ];
        assert_eq!(
            group_episodes(&infos, &[]),
            vec![
                SeasonEpisodes {
                    season: 0,
                    episodes: vec![view(0, 1, Some("Special"), false)],
                },
                SeasonEpisodes {
                    season: 1,
                    episodes: vec![
                        view(1, 1, Some("Pilot"), false),
                        view(1, 2, Some("The Fire"), false),
                    ],
                },
                SeasonEpisodes {
                    season: 2,
                    episodes: vec![view(2, 1, Some("Back"), false), view(2, 2, None, false),],
                },
            ]
        );
    }

    #[test]
    fn group_episodes_carries_image_and_runtime_through() {
        let infos = vec![
            info_art(
                1,
                2,
                Some("The Fire"),
                Some("https://img.example.com/ep2-medium.jpg"),
                Some(44),
            ),
            info_art(1, 1, Some("Pilot"), None, None),
            info_art(
                2,
                1,
                Some("Back"),
                Some("https://img.example.com/s2e1-original.jpg"),
                Some(51),
            ),
        ];
        // Watched marking is unaffected by the artwork fields.
        let grouped = group_episodes(&infos, &[(1, 1)]);
        assert_eq!(
            grouped,
            vec![
                SeasonEpisodes {
                    season: 1,
                    episodes: vec![
                        view_art(1, 1, Some("Pilot"), true, None, None),
                        view_art(
                            1,
                            2,
                            Some("The Fire"),
                            false,
                            Some("https://img.example.com/ep2-medium.jpg"),
                            Some(44),
                        ),
                    ],
                },
                SeasonEpisodes {
                    season: 2,
                    episodes: vec![view_art(
                        2,
                        1,
                        Some("Back"),
                        false,
                        Some("https://img.example.com/s2e1-original.jpg"),
                        Some(51),
                    )],
                },
            ]
        );
    }

    #[test]
    fn marks_only_listed_coordinates_watched() {
        let infos = vec![
            info(1, 1, Some("Pilot")),
            info(1, 2, Some("The Fire")),
            info(1, 3, Some("Manhunt")),
        ];
        let grouped = group_episodes(&infos, &[(1, 1), (1, 3), (9, 9)]);
        assert_eq!(
            grouped,
            vec![SeasonEpisodes {
                season: 1,
                episodes: vec![
                    view(1, 1, Some("Pilot"), true),
                    view(1, 2, Some("The Fire"), false),
                    view(1, 3, Some("Manhunt"), true),
                ],
            }]
        );
    }

    #[test]
    fn mark_watched_sets_and_clears_flags() {
        let mut views = vec![
            view(1, 1, Some("Pilot"), false),
            view(1, 2, Some("The Fire"), true),
            view(2, 1, None, true),
        ];
        mark_watched(&mut views, &[(1, 1), (2, 1)]);
        assert_eq!(
            views,
            vec![
                view(1, 1, Some("Pilot"), true),
                view(1, 2, Some("The Fire"), false),
                view(2, 1, None, true),
            ]
        );
        // An empty watched list clears everything.
        mark_watched(&mut views, &[]);
        assert!(views.iter().all(|view| !view.watched));
    }

    #[test]
    fn empty_input_groups_to_no_seasons() {
        assert_eq!(group_episodes(&[], &[(1, 1)]), Vec::<SeasonEpisodes>::new());
        assert_eq!(group_episodes(&[], &[]), Vec::<SeasonEpisodes>::new());
    }

    #[test]
    fn season_labels_specials_and_numbered_seasons() {
        assert_eq!(season_label(0), "Specials");
        assert_eq!(season_label(1), "Season 1");
        assert_eq!(season_label(12), "Season 12");
    }

    #[test]
    fn next_unwatched_is_none_for_empty_series() {
        let empty = series(vec![]);
        assert_eq!(next_unwatched(&empty), None);
        assert_eq!(unwatched_count(&empty), 0);
        // A season group with no episodes is empty too.
        let no_episodes = series(vec![season_group(1, vec![])]);
        assert_eq!(next_unwatched(&no_episodes), None);
        assert_eq!(unwatched_count(&no_episodes), 0);
    }

    #[test]
    fn next_unwatched_is_none_when_all_watched() {
        let all_watched = series(vec![
            season_group(0, vec![view(0, 1, Some("Special"), true)]),
            season_group(
                1,
                vec![
                    view(1, 1, Some("Pilot"), true),
                    view(1, 2, Some("The Fire"), true),
                ],
            ),
        ]);
        assert_eq!(next_unwatched(&all_watched), None);
        assert_eq!(unwatched_count(&all_watched), 0);
    }

    #[test]
    fn next_unwatched_is_first_unwatched_across_seasons() {
        let show = series(vec![
            season_group(
                1,
                vec![
                    view(1, 1, Some("Pilot"), true),
                    view(1, 2, Some("The Fire"), true),
                ],
            ),
            season_group(
                2,
                vec![
                    view(2, 1, Some("Back"), false),
                    view(2, 2, Some("Again"), false),
                ],
            ),
        ]);
        assert_eq!(next_unwatched(&show), Some(next(2, 1, Some("Back"))));
        assert_eq!(unwatched_count(&show), 2);
    }

    #[test]
    fn next_unwatched_skips_specials_when_regular_unwatched_exists() {
        let show = series(vec![
            season_group(0, vec![view(0, 1, Some("Special"), false)]),
            season_group(
                1,
                vec![
                    view(1, 1, Some("Pilot"), true),
                    view(1, 2, Some("The Fire"), false),
                ],
            ),
        ]);
        // The unwatched special (season 0 sorts first) must not pre-empt
        // the unwatched regular episode.
        assert_eq!(next_unwatched(&show), Some(next(1, 2, Some("The Fire"))));
        // The count still includes the special.
        assert_eq!(unwatched_count(&show), 2);
    }

    #[test]
    fn next_unwatched_falls_back_to_specials_only_series() {
        let show = series(vec![season_group(
            0,
            vec![
                view(0, 1, Some("Special"), true),
                view(0, 2, Some("Extra"), false),
                view(0, 3, Some("Later"), false),
            ],
        )]);
        assert_eq!(next_unwatched(&show), Some(next(0, 2, Some("Extra"))));
        assert_eq!(unwatched_count(&show), 2);
    }

    #[test]
    fn next_unwatched_falls_back_to_specials_when_regular_all_watched() {
        let show = series(vec![
            season_group(0, vec![view(0, 1, Some("Special"), false)]),
            season_group(1, vec![view(1, 1, Some("Pilot"), true)]),
        ]);
        // No unwatched season >= 1 episode exists, so the fallback applies.
        assert_eq!(next_unwatched(&show), Some(next(0, 1, Some("Special"))));
    }

    #[test]
    fn next_unwatched_is_independent_of_unsorted_input() {
        let sorted = series(vec![
            season_group(
                1,
                vec![
                    view(1, 1, Some("Pilot"), true),
                    view(1, 2, Some("The Fire"), false),
                ],
            ),
            season_group(2, vec![view(2, 1, Some("Back"), false)]),
        ]);
        let unsorted = series(vec![
            season_group(2, vec![view(2, 1, Some("Back"), false)]),
            season_group(
                1,
                vec![
                    view(1, 2, Some("The Fire"), false),
                    view(1, 1, Some("Pilot"), true),
                ],
            ),
        ]);
        assert_eq!(next_unwatched(&unsorted), next_unwatched(&sorted));
        assert_eq!(
            next_unwatched(&unsorted),
            Some(next(1, 2, Some("The Fire")))
        );
        assert_eq!(unwatched_count(&unsorted), unwatched_count(&sorted));
    }

    #[test]
    fn next_after_episode_is_verified_list_only() {
        // Verified-only (issue #25): the next episode is the smallest
        // listed coordinate strictly after the current one — never an
        // invented S/E+1.
        let show = series(vec![
            season_group(
                1,
                vec![
                    view(1, 1, Some("Pilot"), true),
                    view(1, 3, Some("Manhunt"), false),
                ],
            ),
            season_group(2, vec![view(2, 1, Some("Back"), false)]),
        ]);
        // Gap in numbering: S01E02 is not invented; S01E03 is next.
        assert_eq!(next_after_episode(&show, 1, 1), Some((1, 3)));
        // Season rollover comes from the list itself.
        assert_eq!(next_after_episode(&show, 1, 3), Some((2, 1)));
        // At/past the final listed episode: no verified next — an
        // unverified +1 must never be invented for autoplay.
        assert_eq!(next_after_episode(&show, 2, 1), None);
        assert_eq!(next_after_episode(&show, 9, 9), None);
        assert_eq!(next_after_episode(&series(vec![]), 1, 1), None);
        // Unsorted input order does not matter.
        let mut reversed = show.clone();
        reversed.seasons.reverse();
        assert_eq!(next_after_episode(&reversed, 1, 3), Some((2, 1)));
    }

    #[test]
    fn next_after_episode_defers_specials_after_regular_episodes() {
        // Season 0 sorts before season 1, so after a regular episode a
        // special is never the chronological next (the specials
        // deferral `next_unwatched` also applies); after a special the
        // next listed episode follows normally.
        let show = series(vec![
            season_group(0, vec![view(0, 1, Some("Special"), false)]),
            season_group(1, vec![view(1, 1, Some("Pilot"), false)]),
        ]);
        assert_eq!(next_after_episode(&show, 1, 1), None);
        assert_eq!(next_after_episode(&show, 0, 1), Some((1, 1)));
    }

    #[test]
    fn prev_before_episode_is_verified_list_only() {
        // Mirror of next_after_episode (issue #36 Prev button): the
        // largest listed coordinate strictly before the current one.
        let show = series(vec![
            season_group(
                1,
                vec![
                    view(1, 1, Some("Pilot"), true),
                    view(1, 3, Some("Manhunt"), false),
                ],
            ),
            season_group(2, vec![view(2, 1, Some("Back"), false)]),
        ]);
        // Gap: before S01E03 is S01E01, never an invented S01E02.
        assert_eq!(prev_before_episode(&show, 1, 3), Some((1, 1)));
        assert_eq!(prev_before_episode(&show, 1, 2), Some((1, 1)));
        // Season rollover back comes from the list itself.
        assert_eq!(prev_before_episode(&show, 2, 1), Some((1, 3)));
        // First listed episode / past-the-start: no verified prev.
        assert_eq!(prev_before_episode(&show, 1, 1), None);
        assert_eq!(prev_before_episode(&show, 0, 9), None);
        assert_eq!(prev_before_episode(&series(vec![]), 1, 1), None);
        let mut reversed = show.clone();
        reversed.seasons.reverse();
        assert_eq!(prev_before_episode(&reversed, 2, 1), Some((1, 3)));
    }

    #[test]
    fn prev_before_episode_mirrors_specials_ordering() {
        // Season 0 sorts before season 1 (same ordering as
        // next_after_episode): prev of S01E01 is the special, and a
        // special has no prev.
        let show = series(vec![
            season_group(0, vec![view(0, 1, Some("Special"), false)]),
            season_group(1, vec![view(1, 1, Some("Pilot"), false)]),
        ]);
        assert_eq!(prev_before_episode(&show, 1, 1), Some((0, 1)));
        assert_eq!(prev_before_episode(&show, 0, 1), None);
    }

    #[test]
    fn next_unwatched_passes_title_none_through() {
        let show = series(vec![season_group(
            1,
            vec![view(1, 1, Some("Pilot"), true), view(1, 2, None, false)],
        )]);
        assert_eq!(next_unwatched(&show), Some(next(1, 2, None)));
    }

    #[test]
    fn unwatched_count_includes_specials_and_all_seasons() {
        let show = series(vec![
            season_group(
                0,
                vec![
                    view(0, 1, Some("Special"), false),
                    view(0, 2, Some("Extra"), true),
                ],
            ),
            season_group(
                1,
                vec![
                    view(1, 1, Some("Pilot"), false),
                    view(1, 2, Some("The Fire"), false),
                ],
            ),
            season_group(2, vec![view(2, 1, Some("Back"), true)]),
        ]);
        assert_eq!(unwatched_count(&show), 3);
    }

    #[test]
    fn season_progress_counts_watched_and_total_per_season_and_overall() {
        // Table: (case, series, per-season (season,watched,total), overall)
        // Specials (season 0) count like every other season here; only
        // numbered season-0 episodes reach this layer at all (TVMaze
        // parsing skips unnumbered specials), unlike `next_unwatched`
        // where specials are deprioritised.
        type ProgressCase = (
            &'static str,
            SeriesEpisodes,
            Vec<(u32, usize, usize)>,
            (usize, usize),
        );
        let cases: Vec<ProgressCase> = vec![
            ("empty series", series(vec![]), vec![], (0, 0)),
            (
                "empty season group",
                series(vec![season_group(1, vec![])]),
                vec![(1, 0, 0)],
                (0, 0),
            ),
            (
                "all watched incl numbered specials",
                series(vec![
                    season_group(
                        0,
                        vec![
                            view(0, 1, Some("Special"), true),
                            view(0, 2, Some("Extra"), true),
                        ],
                    ),
                    season_group(
                        1,
                        vec![
                            view(1, 1, Some("Pilot"), true),
                            view(1, 2, Some("The Fire"), true),
                        ],
                    ),
                ]),
                vec![(0, 2, 2), (1, 2, 2)],
                (4, 4),
            ),
            (
                "partial across seasons incl specials",
                series(vec![
                    season_group(
                        0,
                        vec![
                            view(0, 1, Some("Special"), true),
                            view(0, 2, Some("Extra"), false),
                        ],
                    ),
                    season_group(
                        1,
                        vec![
                            view(1, 1, Some("Pilot"), true),
                            view(1, 2, Some("The Fire"), false),
                            view(1, 3, Some("Manhunt"), false),
                        ],
                    ),
                    season_group(2, vec![view(2, 1, Some("Back"), false)]),
                ]),
                vec![(0, 1, 2), (1, 1, 3), (2, 0, 1)],
                (2, 6),
            ),
        ];
        for (case, show, expected_seasons, expected_overall) in cases {
            let progress = series_progress(&show);
            let seasons: Vec<(u32, usize, usize)> = progress
                .seasons
                .iter()
                .map(|p| (p.season, p.watched, p.total))
                .collect();
            assert_eq!(seasons, expected_seasons, "case: {case}");
            assert_eq!(
                (progress.watched, progress.total),
                expected_overall,
                "case: {case}"
            );
            // The single counting core backs `unwatched_count` too.
            assert_eq!(
                unwatched_count(&show),
                progress.total - progress.watched,
                "case: {case}"
            );
            for (season, expected) in show.seasons.iter().zip(&progress.seasons) {
                assert_eq!(season_progress(season), *expected, "case: {case}");
                assert_eq!(expected.unwatched(), expected.total - expected.watched);
            }
        }
    }
    #[test]
    fn cached_episode_thumbnails_resolve_only_cache_hits_by_coords() {
        // Seed the artwork cache exactly where `artwork_service::fetch`
        // would write (issue #82: the Details page used to stat this
        // per row per frame; resolution now happens once at load).
        let url = "https://img.example.com/issue82-episodes-test/cached-thumb.jpg";
        let path = artwork_service::local_path_for(url);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("artwork cache dir");
        }
        std::fs::write(&path, b"fake-jpeg-bytes").expect("seed artwork cache");

        let series = SeriesEpisodes {
            show_name: "Dark".to_string(),
            show_id: 1,
            poster_url: None,
            seasons: vec![SeasonEpisodes {
                season: 1,
                episodes: vec![
                    view_art(1, 1, None, false, Some(url), None),
                    view_art(
                        1,
                        2,
                        None,
                        false,
                        Some("https://img.example.com/issue82-episodes-test/never-fetched.jpg"),
                        None,
                    ),
                    view_art(1, 3, None, false, None, None),
                ],
            }],
        };

        let thumbnails = cached_episode_thumbnails(&series);
        let _ = std::fs::remove_file(&path);

        assert_eq!(
            thumbnails.get(&(1, 1)),
            Some(&path),
            "a cached still resolves to its local path"
        );
        assert!(
            !thumbnails.contains_key(&(1, 2)),
            "a never-fetched still stays absent (gradient fallback)"
        );
        assert!(
            !thumbnails.contains_key(&(1, 3)),
            "an image-less episode stays absent"
        );
    }
}
