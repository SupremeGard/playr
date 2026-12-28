mod episode;
mod listing;

pub(super) use episode::pick_index;

use super::catalog::{
    CatalogLog, PrimarySource, ScreeningPolicy, SearchHits, archive_fallback_hits, screen_hit,
};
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

pub(super) use listing::print_listing;

pub(super) const SEARCH_LIMIT: usize = 10;

pub(super) fn find(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    args: &FindArgs,
) -> Result<()> {
    let query = args.query.join(" ");
    let query = query.trim();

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

enum AttemptOutcome {
    Next(Error),
    Return(Result<()>),
}

struct CatalogPlay<'a> {
    cli: &'a Cli,
    player: &'a Player,
    spec: &'a FormatSpec,
    season: Option<u32>,
    episode: Option<u32>,
}

impl CatalogPlay<'_> {
    fn play_hit(
        &self,
        ytdlp: &mut YtDlp,
        hit: &Hit,
        history: &mut PlayHistory,
        allow_adult: bool,
    ) -> AttemptOutcome {
        let cli = self.cli;
        let (start_secs, remembered_pref) = history.remembered(&hit.title);
        let source = match screen_hit(
            hit,
            cli.quality,
            allow_adult,
            CatalogLog::Play,
            ScreeningPolicy::SkipAll,
        ) {
            Ok(source) => source,
            Err(error) => return AttemptOutcome::Next(error),
        };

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
                    let stored_pref = outcome.subtitle_pref.or_else(|| remembered_pref.clone());
                    history.record_play(hit, outcome.position_secs, stored_pref);
                }
                AttemptOutcome::Return(Ok(()))
            }
            Err(error) if error.is_usage() => AttemptOutcome::Return(Err(error)),
            Err(error) => {
                eprintln!("playr: that copy failed ({error}); trying the next match");
                AttemptOutcome::Next(error)
            }
        }
    }

    fn play_archive_fallback(
        &self,
        ytdlp: &mut YtDlp,
        fallback: &mut ArchiveFallbackInputs<'_>,
    ) -> Result<Option<AttemptOutcome>> {
        let context = fallback.context;
        let search_query = fallback.search_query;
        let primary = fallback.primary;
        let allow_adult = fallback.allow_adult;
        let history = &mut *fallback.history;
        let Some(archive_hits) =
            archive_fallback_hits(self.cli.no_torrent, primary, context, search_query)
        else {
            return Ok(None);
        };
        let mut last_source_error: Option<Error> = None;
        for hit in &archive_hits {
            let cli = self.cli;
            let source = match screen_hit(
                hit,
                cli.quality,
                allow_adult,
                CatalogLog::Play,
                ScreeningPolicy::PropagateUsage,
            ) {
                Ok(source) => source,
                Err(error) if error.is_usage() => return Err(error),
                Err(error) => {
                    last_source_error = Some(error);
                    continue;
                }
            };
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
            return Ok(Some(AttemptOutcome::Return(result.map(|_position| ()))));
        }
        Ok(last_source_error.map(AttemptOutcome::Next))
    }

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
                primary: search.primary,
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

pub(super) struct ArchiveFallbackInputs<'a> {
    pub(super) context: &'a SearchContext,
    pub(super) search_query: &'a str,
    pub(super) history: &'a mut PlayHistory,
    pub(super) allow_adult: bool,
    pub(super) primary: PrimarySource,
}

struct CatalogSearch<'a> {
    context: &'a SearchContext,
    query: &'a str,
    search_query: &'a str,
    hits: &'a [Hit],
    start: usize,
    primary: PrimarySource,
}

pub(super) struct CatalogQuery<'a> {
    pub(super) query: &'a str,
    pub(super) search_query: &'a str,
    pub(super) season: Option<u32>,
    pub(super) episode: Option<u32>,
}

pub(super) fn search_hits(
    cli: &Cli,
    context: &SearchContext,
    query: &CatalogQuery<'_>,
) -> Result<SearchHits> {
    let mut hits = if cli.no_torrent {
        Vec::new()
    } else {
        crate::engine::search_torrent_group(context, query.search_query)
    };
    let primary = if hits.is_empty() {
        hits = crate::engine::search_archive(context, query.search_query)?;
        PrimarySource::Archive
    } else {
        PrimarySource::Torrent
    };
    search::prefer_episode(&mut hits, query.season, query.episode);
    if hits.is_empty() {
        return Err(Error::NoMatch(query.query.to_string()));
    }
    Ok(SearchHits { hits, primary })
}

pub(super) struct FindJob<'a> {
    pub(super) cli: &'a Cli,
    pub(super) player: &'a Player,
    pub(super) ytdlp: &'a YtDlp,
    pub(super) spec: &'a FormatSpec,
    pub(super) args: &'a FindArgs,
    pub(super) query: &'a str,
    pub(super) search_query: &'a str,
    pub(super) season: Option<u32>,
    pub(super) episode: Option<u32>,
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
    let search = search_hits(cli, &context, &query_input)?;

    if args.list || args.json {
        print_listing(query, season, episode, &search.hits, args.json);
        return Ok(());
    }

    let start = pick_index(&search.hits, args.pick)?;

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
            hits: &search.hits,
            start,
            primary: search.primary,
        },
        job.history.take(),
    )
}

#[cfg(test)]
mod tests;
