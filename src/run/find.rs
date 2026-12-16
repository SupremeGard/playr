//! `playr find`: catalog search, episode ranking, and play/serve dispatch.

mod listing;

use super::moderation::hit_moderation_detail;
use super::moderation::log_chosen_source;
use super::playback::{PlayTarget, play_inner};
use super::record::PlayHistory;
use super::serve::{MagnetRequest, ServeFindJob, magnet, serve_find_with_episode};
use crate::cli::{Cli, FindArgs};
use crate::engine::SearchContext;
use crate::error::{Error, Result};
use crate::history::SubtitlePref;
use crate::media::{FormatSpec, is_magnet};
use crate::player::Player;
use crate::search::{self, Hit};
use crate::ytdlp::YtDlp;
use tracing::{debug, info};

pub(super) use listing::print_listing;

/// How many catalog matches `find` considers before picking one.
pub(super) const SEARCH_LIMIT: usize = 10;

/// Search by title, then play the chosen match.
///
/// The torrent indexes (YTS, then 1337x Movies) are the main search
/// engines: when they find anything, their hits are the matches. Only when
/// neither has the title (or `--no-torrent` was given, or both are
/// unreachable) does the search fall back to the Internet Archive. A
/// torrent match resolves to a magnet link and is played through the
/// embedded torrent engine like any other magnet; an archive match
/// plays its direct file URL.
pub(super) fn find(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    args: &FindArgs,
) -> Result<()> {
    let query = args.query.join(" ");
    let query = query.trim();

    // Season/episode come from --season/--episode when given, else from
    // an S/E token in the query text itself ("breaking bad s01e02"). In
    // the token case the marker is stripped from the text engines see;
    // a plain title (the movie path) is passed through untouched.
    let (search_query, parsed_season, parsed_episode) = crate::release::query_episode(query);
    let season = cli.season.or(parsed_season);
    let episode = cli.episode.or(parsed_episode);
    find_with_episode(FindJob {
        cli,
        player,
        ytdlp,
        spec,
        args,
        query,
        search_query: &search_query,
        season,
        episode,
        history: None,
    })
}

/// Resolve the effective subtitle request for a catalog play: an
/// explicit CLI `--sub-lang` or `--sub-pick` (either one given) wins
/// unchanged; only when both are absent does the remembered
/// preference for the title apply — a remembered language becomes
/// `sub_lang`, a remembered explicit no-subtitles choice becomes
/// `sub_pick = Some(0)`, and no memory leaves both unset.
fn effective_subtitle(
    cli_sub_lang: Option<&str>,
    cli_sub_pick: Option<usize>,
    remembered: Option<&SubtitlePref>,
) -> (Option<String>, Option<usize>) {
    if cli_sub_lang.is_some() || cli_sub_pick.is_some() {
        return (cli_sub_lang.map(ToOwned::to_owned), cli_sub_pick);
    }
    match remembered {
        Some(SubtitlePref::Lang(lang)) => (Some(lang.clone()), None),
        Some(SubtitlePref::None) => (None, Some(0)),
        None => (None, None),
    }
}

/// Result of one catalog-hit attempt in the find/play loop.
enum AttemptOutcome {
    /// This copy failed; try the next match with this error as fallback.
    Next(Error),
    /// Stop searching and return this result (success or fatal error).
    Return(Result<()>),
}

/// Catalog play inputs shared by the find/`--next` hit loop.
struct CatalogPlay<'a> {
    cli: &'a Cli,
    player: &'a Player,
    spec: &'a FormatSpec,
    season: Option<u32>,
    episode: Option<u32>,
}

impl CatalogPlay<'_> {
    /// Try one chosen catalog hit, preserving the play/fall-through rules.
    fn play_hit(
        &self,
        ytdlp: &mut YtDlp,
        hit: &Hit,
        history: &mut PlayHistory,
        allow_adult: bool,
    ) -> AttemptOutcome {
        let cli = self.cli;
        // Remembered resume position and subtitle preference for this
        // title resolved from one lookup (issue #113): the pref is
        // applied when the CLI gave neither `--sub-lang` nor
        // `--sub-pick`, and carried forward into the new history entry
        // so the memory survives episodes that make no explicit choice.
        let (start_secs, remembered_pref) = history.remembered(&hit.title);
        let source = match search::best_source(hit, cli.quality) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("playr: skipping \"{}\": {error}", hit.describe());
                return AttemptOutcome::Next(error);
            }
        };
        // Playback gate for the chosen hit (defense in depth over the
        // engine filter): a blocked/uncertain hit is a failed copy —
        // log it and fall through to the next match, never fatal here.
        if let Some(detail) = hit_moderation_detail(allow_adult, hit, &source.url) {
            eprintln!(
                "playr: skipping \"{}\": blocked by adult-content filter: {detail}",
                hit.describe()
            );
            return AttemptOutcome::Next(Error::ModerationBlocked { detail });
        }
        log_chosen_source(hit, &source);
        info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match");

        if !is_magnet(&source.url) {
            let result = play_inner(
                ytdlp,
                &PlayTarget {
                    cli,
                    player: self.player,
                    spec: self.spec,
                    target: &source.url,
                    start_secs,
                },
            );
            // A non-magnet play makes no subtitle choice: carry the
            // remembered pref forward unchanged.
            history.record_if_played(cli, hit, &result, remembered_pref.clone());
            return AttemptOutcome::Return(result.map(|_position| ()));
        }
        let (effective_sub_lang, effective_sub_pick) = effective_subtitle(
            cli.sub_lang.as_deref(),
            cli.sub_pick,
            remembered_pref.as_ref(),
        );
        match magnet(&MagnetRequest {
            cli,
            player: self.player,
            target: &source.url,
            season: self.season,
            episode: self.episode,
            file_hint: cli.torrent_file.as_deref(),
            sub_lang: effective_sub_lang.as_deref(),
            sub_pick: effective_sub_pick,
            start_secs,
        }) {
            Ok(outcome) => {
                if !cli.dry_run {
                    // An explicit choice this play overwrites; when
                    // embedded derived nothing new (e.g. a tagless
                    // automatic play), carry the applied remembered
                    // pref forward so the memory does not die.
                    let stored_pref = outcome.subtitle_pref.or_else(|| remembered_pref.clone());
                    history.record_play(hit, outcome.position_secs, stored_pref);
                }
                AttemptOutcome::Return(Ok(()))
            }
            // Usage errors (e.g. --print-url on a magnet) are the caller's
            // mistake, not this copy's; retrying another copy cannot help.
            Err(error) if error.is_usage() => AttemptOutcome::Return(Err(error)),
            Err(error) => {
                eprintln!("playr: that copy failed ({error}); trying the next match");
                AttemptOutcome::Next(error)
            }
        }
    }

    /// Archive fallback after every torrent copy failed.
    fn play_archive_fallback(
        &self,
        ytdlp: &mut YtDlp,
        fallback: &mut ArchiveFallbackInputs<'_>,
    ) -> Result<Option<AttemptOutcome>> {
        let context = fallback.context;
        let search_query = fallback.search_query;
        let history = &mut *fallback.history;
        let allow_adult = fallback.allow_adult;
        if self.cli.no_torrent {
            return Ok(None);
        }
        let archive_hits = match crate::engine::search_archive(context, search_query) {
            Ok(hits) => hits,
            Err(error) => {
                debug!(%error, "archive fallback search failed; reporting last torrent error");
                Vec::new()
            }
        };
        let Some(hit) = archive_hits.first() else {
            return Ok(None);
        };
        let cli = self.cli;
        let source = search::best_source(hit, cli.quality)?;
        if let Some(detail) = hit_moderation_detail(allow_adult, hit, &source.url) {
            eprintln!(
                "playr: skipping \"{}\": blocked by adult-content filter: {detail}",
                hit.describe()
            );
            return Ok(Some(AttemptOutcome::Next(Error::ModerationBlocked {
                detail,
            })));
        }
        log_chosen_source(hit, &source);
        info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match");
        let (start_secs, remembered_pref) = history.remembered(&hit.title);
        let result = play_inner(
            ytdlp,
            &PlayTarget {
                cli,
                player: self.player,
                spec: self.spec,
                target: &source.url,
                start_secs,
            },
        );
        history.record_if_played(cli, hit, &result, remembered_pref);
        Ok(Some(AttemptOutcome::Return(result.map(|_position| ()))))
    }

    /// Try the chosen match and each following one, then the Archive
    /// fallback, preserving the fatal-usage versus fall-through split.
    fn play_catalog(
        &self,
        ytdlp: &mut YtDlp,
        search: &CatalogSearch<'_>,
        history: Option<PlayHistory>,
    ) -> Result<()> {
        let cli = self.cli;
        let query = search.query;
        let hits = search.hits;
        let start = search.start;
        // A torrent hit can be dead in practice — YTS's seed counts are stale,
        // and the embedded engine then waits (up to its 120s metadata
        // timeout) for metadata no peer ever sends. That must not end the
        // search: try the chosen match, then each following one, and
        // finally the Archive's best copy. A VPN-down error is fatal
        // instead (see `Error::is_usage`): no copy can work without a VPN.
        // Resume positions keyed by the exact (normalized) hit title: a
        // catalog hit whose title was recorded with a position resumes
        // there. `--continue` picks the latest title; this lookup is what
        // attaches the saved position to the chosen hit.
        let mut history = history.unwrap_or_else(|| PlayHistory::load(cli.profile.as_deref()));
        let allow_adult = crate::moderation::effective_allow_adult(cli.allow_adult);
        let mut last_error: Option<Error> = None;
        for hit in &hits[start..] {
            match self.play_hit(ytdlp, hit, &mut history, allow_adult) {
                AttemptOutcome::Next(error) => last_error = Some(error),
                AttemptOutcome::Return(result) => return result,
            }
        }

        if let Some(outcome) = self.play_archive_fallback(
            ytdlp,
            &mut ArchiveFallbackInputs {
                context: search.context,
                search_query: search.search_query,
                history: &mut history,
                allow_adult,
            },
        )? {
            match outcome {
                AttemptOutcome::Next(error) => last_error = Some(error),
                AttemptOutcome::Return(result) => return result,
            }
        }

        Err(last_error.unwrap_or_else(|| Error::NoMatch(query.to_string())))
    }
}

/// Inputs for [`CatalogPlay::play_archive_fallback`], bundled so the
/// fallback helper stays within the argument budget.
pub(super) struct ArchiveFallbackInputs<'a> {
    /// Search context used for the archive query.
    pub(super) context: &'a SearchContext,
    /// Query text sent to the archive engine.
    pub(super) search_query: &'a str,
    /// Loaded history for resume positions, subtitle memory, and saving
    /// the recorded play through the same in-memory document.
    pub(super) history: &'a mut PlayHistory,
    /// Admin-gated adult-filter allowance.
    pub(super) allow_adult: bool,
}

/// Inputs for [`CatalogPlay::play_catalog`], bundled so the catalog
/// loop stays within the argument budget.
struct CatalogSearch<'a> {
    context: &'a SearchContext,
    query: &'a str,
    search_query: &'a str,
    hits: &'a [Hit],
    start: usize,
}

/// Shared query fields for the find/serve search pipeline.
pub(super) struct CatalogQuery<'a> {
    /// Original display/error query text.
    pub(super) query: &'a str,
    /// Query text sent to the engines.
    pub(super) search_query: &'a str,
    /// Requested season, if any.
    pub(super) season: Option<u32>,
    /// Requested episode, if any.
    pub(super) episode: Option<u32>,
}

/// Search torrent indexes (unless disabled), falling back to the
/// Internet Archive, then order requested episodes first.
pub(super) fn search_hits(
    cli: &Cli,
    context: &SearchContext,
    query: &CatalogQuery<'_>,
) -> Result<Vec<Hit>> {
    let mut hits = if cli.no_torrent {
        Vec::new()
    } else {
        crate::engine::search_torrent_group(context, query.search_query)
    };
    if hits.is_empty() {
        hits = crate::engine::search_archive(context, query.search_query)?;
    }
    // Requested episodes first (stable within each side); with no
    // season requested this is a no-op and movie order is unchanged.
    prefer_episode(&mut hits, query.season, query.episode);
    if hits.is_empty() {
        return Err(Error::NoMatch(query.query.to_string()));
    }
    Ok(hits)
}

/// Inputs for [`find_with_episode`], bundled so the shared find/play
/// pipeline stays within the argument budget.
pub(super) struct FindJob<'a> {
    /// Parsed CLI options.
    pub(super) cli: &'a Cli,
    /// Selected player wrapper.
    pub(super) player: &'a Player,
    /// Configured yt-dlp wrapper.
    pub(super) ytdlp: &'a YtDlp,
    /// Format selector spec.
    pub(super) spec: &'a FormatSpec,
    /// Find subcommand arguments.
    pub(super) args: &'a FindArgs,
    /// Original display/error query text.
    pub(super) query: &'a str,
    /// Query text sent to the engines.
    pub(super) search_query: &'a str,
    /// Requested season, if any.
    pub(super) season: Option<u32>,
    /// Requested episode, if any.
    pub(super) episode: Option<u32>,
    /// History already loaded by `--next` / `--continue`, reused by
    /// the play pipeline so the command loads and saves it once.
    pub(super) history: Option<PlayHistory>,
}

pub(super) fn find_with_episode(mut job: FindJob<'_>) -> Result<()> {
    let cli = job.cli;
    let player = job.player;
    let args = job.args;
    let query = job.query;
    let search_query = job.search_query;
    let season = job.season;
    let episode = job.episode;
    if cli.serve || args.serve_find {
        return serve_find_with_episode(&ServeFindJob {
            cli,
            ytdlp: job.ytdlp,
            spec: job.spec,
            args,
            query,
            search_query,
            season,
            episode,
        });
    }
    // Serve resolution is a sibling pipeline (same search, same
    // fall-through, but the chosen source is served/printed instead
    // of played), entered from either spelling: global --serve with
    // find, or the find-only --serve-find the extension uses.
    let mut ytdlp = job.ytdlp.clone();
    let context = SearchContext {
        quality: cli.quality,
        limit: SEARCH_LIMIT,
        season,
        episode,
        allow_adult: crate::moderation::effective_allow_adult(cli.allow_adult),
    };
    let query_input = CatalogQuery {
        query,
        search_query,
        season,
        episode,
    };
    let hits = search_hits(cli, &context, &query_input)?;

    if args.list || args.json {
        print_listing(query, season, episode, &hits, args.json);
        return Ok(());
    }

    let start = pick_index(&hits, args.pick)?;

    let catalog = CatalogPlay {
        cli,
        player,
        spec: job.spec,
        season,
        episode,
    };
    catalog.play_catalog(
        &mut ytdlp,
        &CatalogSearch {
            context: &context,
            query,
            search_query,
            hits: &hits,
            start,
        },
        job.history.take(),
    )
}

/// Tiered stable ordering for a series request: hits are sorted by
/// tier with a stable sort, so ranking within each tier is preserved
/// exactly. No season requested: order untouched (movie path).
///
/// With an episode requested (`s`/`e`):
/// 0. exact episode: season == s && episode == e (no range end)
/// 1. episode range: season == s && start <= e <= end
/// 2. matching-season pack: is_pack && season == s && episode.is_none()
/// 3. covering pack (see the note in `episode_tier`)
/// 4. rest
///
/// Season only: season == s first (today's behaviour), then covering
/// packs, then rest.
pub(super) fn prefer_episode(hits: &mut [Hit], season: Option<u32>, episode: Option<u32>) {
    let Some(season) = season else {
        return;
    };
    hits.sort_by_key(|hit| episode_tier(hit, season, episode));
}

/// Tier for one hit under a requested season (and episode, when given);
/// lower sorts first. See [`prefer_episode`].
fn episode_tier(hit: &Hit, season: u32, episode: Option<u32>) -> u8 {
    // Tier 3 (covering pack): a pack whose encoded range covers the
    // wanted season. Ambiguity, accepted: the release parser does not
    // actually store a season range here — `S01-S05` parses as a bare
    // `S01` (season = Some(1), episode = None, episode_end = None,
    // is_pack = true, indistinguishable from a plain S01 pack), and
    // `episode_end` otherwise carries an *episode* range end
    // (`S01E02-E03`) on non-pack hits. So this tier only fires for hits
    // whose `episode_end` was encoded as a season-range end (season =
    // range start, `<=` the wanted season so an `S01-S05` pack counts
    // for season 1 too, end >= wanted season); real `S01-S05` titles
    // land in tier 2 when the wanted season is their start season and
    // in the rest otherwise. Best-effort ordering only.
    let covering_pack = hit.is_pack
        && hit.episode.is_none()
        && matches!(hit.season, Some(start) if start <= season)
        && hit.episode_end.is_some_and(|end| end >= season);
    episode.map_or_else(
        || {
            if hit.season == Some(season) {
                0
            } else if covering_pack {
                1
            } else {
                2
            }
        },
        |wanted| {
            if hit.season == Some(season)
                && hit.episode == Some(wanted)
                && hit.episode_end.is_none()
            {
                0
            } else if hit.season == Some(season)
                && matches!(
                    (hit.episode, hit.episode_end),
                    (Some(start), Some(end)) if (start..=end).contains(&wanted)
                )
            {
                1
            } else if covering_pack {
                // Checked before tier 2 so a covering pack that also
                // starts at the wanted season ranks below a plain
                // matching-season pack regardless of input order.
                3
            } else if hit.is_pack && hit.season == Some(season) && hit.episode.is_none() {
                2
            } else {
                4
            }
        },
    )
}

pub(super) fn pick_index(hits: &[Hit], wanted: Option<u32>) -> Result<usize> {
    let Some(number) = wanted else {
        return Ok(0);
    };

    let index = usize::try_from(number)
        .ok()
        .and_then(|n| n.checked_sub(1))
        .ok_or(Error::InvalidPick { pick: number })?;

    if hits.get(index).is_some() {
        Ok(index)
    } else {
        Err(Error::PickOutOfRange {
            pick: number,
            available: hits.len(),
        })
    }
}

#[cfg(test)]
mod tests;
