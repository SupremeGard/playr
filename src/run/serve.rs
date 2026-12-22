use super::catalog::{
    CatalogLog, PrimarySource, ScreeningPolicy, archive_fallback_hits, screen_hit,
};
use super::find;
use super::playback::Source;
use super::playback::decide;
use super::playback::fetch_merged;
use super::temp::TempDirGuard;
use crate::cli::{Cli, FindArgs};
use crate::engine::SearchContext;
use crate::error::{Error, Result};
use crate::media::{FormatSpec, is_magnet};
use crate::search::Hit;
use crate::ytdlp::YtDlp;

mod magnet;
use magnet::serve_magnet_run;
pub(super) use magnet::{MagnetRequest, ServeMagnetRequest, magnet, serve_magnet};

fn serve_lines(target: &str, pid: u32) -> String {
    format!("{target}\nPID {pid}\n")
}

fn print_serve_lines(target: &str) -> Result<()> {
    use std::io::Write as _;

    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(serve_lines(target, std::process::id()).as_bytes())
        .map_err(Error::Io)?;
    stdout.flush().map_err(Error::Io)
}

const SIGNAL_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

struct SignalWait {
    #[cfg(not(windows))]
    signals: signal_hook::iterator::Signals,
    #[cfg(windows)]
    terminated: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl SignalWait {
    fn wait_for(&mut self, timeout: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            #[cfg(not(windows))]
            if self.signals.pending().next().is_some() {
                return true;
            }
            #[cfg(windows)]
            if self.terminated.load(std::sync::atomic::Ordering::SeqCst) {
                return true;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return false;
            }
            std::thread::sleep(SIGNAL_POLL_INTERVAL.min(deadline - now));
        }
    }
}

#[cfg(not(windows))]
impl SignalWait {
    fn new() -> Result<Self> {
        signal_hook::iterator::Signals::new([
            signal_hook::consts::SIGTERM,
            signal_hook::consts::SIGINT,
        ])
        .map(|signals| Self { signals })
        .map_err(Error::Io)
    }

    fn wait(&mut self) {
        if let Some(_signal) = self.signals.forever().next() {}
    }
}

#[cfg(windows)]
impl SignalWait {
    fn new() -> Result<Self> {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;

        let terminated = Arc::new(AtomicBool::new(false));
        signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&terminated))
            .map_err(Error::Io)?;
        signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&terminated))
            .map_err(Error::Io)?;
        Ok(Self { terminated })
    }

    fn wait(&mut self) {
        use std::sync::atomic::Ordering;
        use std::time::Duration;

        while !self.terminated.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn ensure_serve_supported(cli: &Cli, find_args: Option<&FindArgs>) -> Result<()> {
    let listing = find_args.is_some_and(|args| args.list || args.json);
    if cli.download || cli.print_url || cli.list_formats || cli.pipe || listing {
        return Err(Error::MagnetFlagsUnsupported);
    }
    Ok(())
}

pub(super) struct ServeFindJob<'a> {
    pub(super) cli: &'a Cli,
    pub(super) ytdlp: &'a YtDlp,
    pub(super) spec: &'a FormatSpec,
    pub(super) args: &'a FindArgs,
    pub(super) query: &'a str,
    pub(super) search_query: &'a str,
    pub(super) season: Option<u32>,
    pub(super) episode: Option<u32>,
}

pub(super) fn serve_find_with_episode(job: &ServeFindJob<'_>) -> Result<()> {
    let cli = job.cli;
    let ytdlp = job.ytdlp;
    let spec = job.spec;
    let args = job.args;
    let query = job.query;
    let search_query = job.search_query;
    let season = job.season;
    let episode = job.episode;
    ensure_serve_supported(cli, Some(args))?;

    let mut ytdlp = ytdlp.clone();
    let context = SearchContext {
        quality: cli.quality,
        limit: find::SEARCH_LIMIT,
        season,
        episode,
        allow_adult: crate::moderation::effective_allow_adult(cli.allow_adult),
    };
    let search = find::search_hits(
        cli,
        &context,
        &find::CatalogQuery {
            query,
            search_query,
            season,
            episode,
        },
    )?;

    let start = find::pick_index(&search.hits, args.pick)?;
    let mut signals = SignalWait::new()?;
    let allow_adult = crate::moderation::effective_allow_adult(cli.allow_adult);
    let mut last_error: Option<Error> = None;
    let catalog = ServeFind {
        cli,
        spec,
        season,
        episode,
        allow_adult,
    };
    for hit in &search.hits[start..] {
        match catalog.try_hit(&mut ytdlp, hit, &mut signals) {
            ServeAttempt::Served => return Ok(()),
            ServeAttempt::Fatal(error) => return Err(error),
            ServeAttempt::Failed(error) => last_error = Some(error),
        }
    }

    match serve_archive_fallback(
        &mut ytdlp,
        &ArchiveServeInputs {
            cli,
            spec,
            context: &context,
            search_query,
            allow_adult,
            primary: search.primary,
        },
        &mut signals,
    )? {
        ArchiveServe::Attempted(result) => return result,
        ArchiveServe::Skipped(Some(error)) => last_error = Some(error),
        ArchiveServe::Skipped(None) => {}
    }

    Err(last_error.unwrap_or_else(|| Error::NoMatch(query.to_string())))
}

enum ServeAttempt {
    Served,
    Failed(Error),
    Fatal(Error),
}

struct ServeFind<'a> {
    cli: &'a Cli,
    spec: &'a FormatSpec,
    season: Option<u32>,
    episode: Option<u32>,
    allow_adult: bool,
}

impl ServeFind<'_> {
    fn try_hit(&self, ytdlp: &mut YtDlp, hit: &Hit, signals: &mut SignalWait) -> ServeAttempt {
        let cli = self.cli;
        let source = match screen_hit(
            hit,
            cli.quality,
            self.allow_adult,
            CatalogLog::Serve,
            ScreeningPolicy::SkipAll,
        ) {
            Ok(source) => source,
            Err(error) => return ServeAttempt::Failed(error),
        };

        let result = if is_magnet(&source.url) {
            serve_magnet_run(
                &ServeMagnetRequest {
                    cli,
                    target: &source.url,
                    season: self.season,
                    episode: self.episode,
                    file_hint: cli.torrent_file.as_deref(),
                    sub_lang: cli.sub_lang.as_deref(),
                    sub_pick: cli.sub_pick,
                },
                signals,
            )
        } else {
            serve_direct_run_with_signals(cli, ytdlp, self.spec, &source.url, signals)
        };
        match result {
            Ok(()) => ServeAttempt::Served,
            Err(error) if error.is_usage() => ServeAttempt::Fatal(error),
            Err(error) => {
                eprintln!("playr: that copy failed ({error}); trying the next match");
                ServeAttempt::Failed(error)
            }
        }
    }
}

enum ArchiveServe {
    Attempted(Result<()>),
    Skipped(Option<Error>),
}

pub(super) struct ArchiveServeInputs<'a> {
    pub(super) cli: &'a Cli,
    pub(super) spec: &'a FormatSpec,
    pub(super) context: &'a SearchContext,
    pub(super) search_query: &'a str,
    pub(super) allow_adult: bool,
    pub(super) primary: PrimarySource,
}

fn serve_archive_fallback(
    ytdlp: &mut YtDlp,
    inputs: &ArchiveServeInputs<'_>,
    signals: &mut SignalWait,
) -> Result<ArchiveServe> {
    let cli = inputs.cli;
    let spec = inputs.spec;
    let context = inputs.context;
    let search_query = inputs.search_query;
    let allow_adult = inputs.allow_adult;
    let Some(archive_hits) =
        archive_fallback_hits(cli.no_torrent, inputs.primary, context, search_query)
    else {
        return Ok(ArchiveServe::Skipped(None));
    };
    let mut last_source_error: Option<Error> = None;
    for hit in &archive_hits {
        let source = match screen_hit(
            hit,
            cli.quality,
            allow_adult,
            CatalogLog::Serve,
            ScreeningPolicy::PropagateUsage,
        ) {
            Ok(source) => source,
            Err(error) if error.is_usage() => return Err(error),
            Err(error) => {
                last_source_error = Some(error);
                continue;
            }
        };
        return Ok(ArchiveServe::Attempted(serve_direct_run_with_signals(
            cli,
            ytdlp,
            spec,
            &source.url,
            signals,
        )));
    }
    Ok(ArchiveServe::Skipped(last_source_error))
}

pub(super) fn serve_direct_run(
    cli: &Cli,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    target: &str,
) -> Result<()> {
    let mut ytdlp = ytdlp.clone();
    let mut signals = SignalWait::new()?;
    serve_direct_run_with_signals(cli, &mut ytdlp, spec, target, &mut signals)
}

fn serve_direct_run_with_signals(
    cli: &Cli,
    ytdlp: &mut YtDlp,
    spec: &FormatSpec,
    target: &str,
    signals: &mut SignalWait,
) -> Result<()> {
    ensure_serve_supported(cli, None)?;

    if cli.dry_run {
        return match decide(cli, ytdlp, spec, target)? {
            Source::Direct(url) => {
                println!("serve {url} (nothing to serve; would print URL + PID and exit)");
                Ok(())
            }
            Source::Merge => {
                println!(
                    "serve merged download of {target} (would fetch to a temp file, print its path + PID, and wait for SIGTERM/SIGINT)"
                );
                Ok(())
            }
        };
    }

    match decide(cli, ytdlp, spec, target)? {
        Source::Direct(url) => print_serve_lines(&url),
        Source::Merge => {
            let dir = TempDirGuard::create(cli.keep)?;
            let media = fetch_merged(cli, ytdlp, spec, target, dir.path())?;
            print_serve_lines(&media.to_string_lossy())?;
            signals.wait();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests;
