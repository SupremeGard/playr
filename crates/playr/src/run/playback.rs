use crate::cli::Cli;
use crate::error::{Error, Result};
use crate::media::{FormatSpec, is_direct_media, is_existing_path, is_local_host, is_url};
use crate::player::{Audio, Plan, PlayOptions, Player};
use crate::ytdlp::{Probe, YtDlp};
use std::fs;
use std::path::PathBuf;
use tracing::debug;

use super::setup::heal_outdated;
use super::temp::TempDirGuard;

#[derive(Debug)]
pub(super) enum Source {
    Direct(String),
    Merge,
}
#[derive(Clone, Copy)]
pub(super) struct PlayTarget<'a> {
    pub(super) cli: &'a Cli,
    pub(super) player: &'a Player,
    pub(super) spec: &'a FormatSpec,
    pub(super) target: &'a str,
    pub(super) start_secs: Option<u64>,
}

pub(super) fn play(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    target: &str,
) -> Result<()> {
    let mut ytdlp = ytdlp.clone();
    let input = PlayTarget {
        cli,
        player,
        spec,
        target,
        start_secs: None,
    };
    play_inner(&mut ytdlp, &input).map(|_position| ())
}
pub(super) fn play_inner(ytdlp: &mut YtDlp, input: &PlayTarget<'_>) -> Result<Option<u64>> {
    let PlayTarget {
        cli,
        player,
        spec,
        target,
        start_secs,
    } = *input;
    if cli.list_formats {
        return list_formats(ytdlp, cli, spec, target);
    }

    if cli.download {
        if !cli.dry_run {
            super::setup::ensure_ytdlp(cli, ytdlp)?;
            probe_and_gate(cli, ytdlp, target, &spec.merge())?;
        }
        let dir = cli.to.clone().unwrap_or_else(|| PathBuf::from("."));
        if !cli.dry_run {
            fs::create_dir_all(&dir).map_err(|source| Error::Directory {
                path: dir.clone(),
                source,
            })?;
        }
        return match ytdlp.download(target, spec, &dir, cli.dry_run) {
            Ok(()) => Ok(None),
            Err(Error::YtDlpFailed { detail }) if crate::ytdlp::is_outdated(&detail) => {
                if heal_outdated(cli, ytdlp, &detail)? {
                    super::moderation::gate_probe(
                        cli,
                        ytdlp.probe_with_selector(target, &spec.merge()),
                    )?;
                    ytdlp.download(target, spec, &dir, cli.dry_run)
                } else {
                    Err(Error::YtDlpFailed { detail })
                }
            }
            .map(|()| None),
            Err(error) => Err(error),
        };
    }

    match decide(cli, ytdlp, spec, target)? {
        Source::Direct(url) => {
            if cli.print_url {
                println!("{url}");
                return Ok(None);
            }
            if !cli.dry_run {
                player.ensure_installed()?;
            }
            let ipc_socket = Player::default_ipc_socket_path();
            player.play_from(PlayOptions {
                target: &url,
                extra: &cli.player_args,
                audio: if cli.audio {
                    Audio::Only
                } else {
                    Audio::WithVideo
                },
                plan: if cli.dry_run {
                    Plan::Print
                } else {
                    Plan::Execute
                },
                subtitle: None,
                start_secs,
                ipc_socket: Some(&ipc_socket),
            })
        }
        Source::Merge => {
            if cli.print_url {
                return Err(Error::StreamNeedsMerge);
            }
            if !cli.dry_run {
                player.ensure_installed()?;
            }
            if cli.pipe {
                return super::pipe::pipe(ytdlp, input);
            }
            if cli.dry_run {
                print_merge_play_plan(target);
                return Ok(None);
            }
            play_merged(ytdlp, input)
        }
    }
}
fn list_formats(
    ytdlp: &mut YtDlp,
    cli: &Cli,
    spec: &FormatSpec,
    target: &str,
) -> Result<Option<u64>> {
    let skip_ytdlp = skip_ytdlp_target(cli, target)?;
    super::setup::ensure_ytdlp(cli, ytdlp)?;
    if !skip_ytdlp {
        probe_and_gate(cli, ytdlp, target, &spec.probe())?;
    }
    match ytdlp.formats(target) {
        Ok(()) => Ok(None),
        Err(Error::YtDlpFailed { detail }) if crate::ytdlp::is_outdated(&detail) => {
            if heal_outdated(cli, ytdlp, &detail)? {
                if !skip_ytdlp {
                    probe_and_gate(cli, ytdlp, target, &spec.probe())?;
                }
                ytdlp.formats(target).map(|()| None)
            } else {
                Err(Error::YtDlpFailed { detail })
            }
        }
        Err(error) => Err(error),
    }
}
fn skip_ytdlp_target(cli: &Cli, target: &str) -> Result<bool> {
    let skip = is_existing_path(target)
        || !is_url(target)
        || cli.no_ytdlp
        || is_direct_media(target)
        || is_local_host(target);
    if skip {
        super::moderation::ensure_resolved_allowed(cli, target, None)?;
    }
    Ok(skip)
}
fn probe_and_gate(cli: &Cli, ytdlp: &mut YtDlp, target: &str, selector: &str) -> Result<Probe> {
    let probe = match ytdlp.probe_with_selector(target, selector) {
        Ok(probe) => probe,
        Err(Error::YtDlpFailed { detail }) if crate::ytdlp::is_outdated(&detail) => {
            if heal_outdated(cli, ytdlp, &detail)? {
                ytdlp.probe_with_selector(target, selector)?
            } else {
                return Err(Error::YtDlpFailed { detail });
            }
        }
        Err(error) => return Err(error),
    };
    super::moderation::ensure_probe_allowed(cli, &probe)?;
    Ok(probe)
}
fn print_merge_play_plan(target: &str) {
    println!("play merged download of {target} (would fetch to a temp file and play it)");
}
pub(super) fn looks_like_title(target: &str) -> bool {
    !is_url(target)
        && !is_existing_path(target)
        && !is_direct_media(target)
        && !target.contains('/')
        && !target.contains('\\')
        && !target.starts_with('-')
        && !target.ends_with(".torrent")
}
pub(super) fn decide(
    cli: &Cli,
    ytdlp: &mut YtDlp,
    spec: &FormatSpec,
    target: &str,
) -> Result<Source> {
    if cli.pipe && !cli.no_ytdlp && is_url(target) && !is_existing_path(target) {
        super::setup::ensure_ytdlp(cli, ytdlp)?;
        if !cli.dry_run {
            probe_and_gate(cli, ytdlp, target, &spec.merge())?;
        }
        return Ok(Source::Merge);
    }

    if skip_ytdlp_target(cli, target)? {
        return Ok(Source::Direct(target.to_string()));
    }

    super::setup::ensure_ytdlp(cli, ytdlp)?;

    match probe_and_gate(cli, ytdlp, target, &spec.probe())? {
        Probe::Single(url) => Ok(Source::Direct(url)),
        Probe::Merge(_) => Ok(Source::Merge),
    }
}
pub(super) fn fetch_merged(
    cli: &Cli,
    ytdlp: &mut YtDlp,
    spec: &FormatSpec,
    target: &str,
    dir: &std::path::Path,
) -> Result<PathBuf> {
    if spec.merge() != spec.merge_unconstrained() {
        probe_and_gate(cli, ytdlp, target, &spec.merge_unconstrained())?;
    }
    match ytdlp.fetch(target, spec, dir) {
        Ok(path) => Ok(path),
        Err(Error::YtDlpFailed { detail }) if crate::ytdlp::is_outdated(&detail) => {
            if heal_outdated(cli, ytdlp, &detail)? {
                super::moderation::gate_probe(cli, ytdlp.probe(target, spec))?;
                if spec.merge() != spec.merge_unconstrained() {
                    super::moderation::gate_probe(
                        cli,
                        ytdlp.probe_with_selector(target, &spec.merge_unconstrained()),
                    )?;
                }
                ytdlp.fetch(target, spec, dir)
            } else {
                Err(Error::YtDlpFailed { detail })
            }
        }
        Err(error) => Err(error),
    }
}
pub(super) fn play_merged(ytdlp: &mut YtDlp, input: &PlayTarget<'_>) -> Result<Option<u64>> {
    let PlayTarget {
        cli,
        player,
        spec,
        target,
        start_secs,
    } = *input;
    if cli.dry_run {
        print_merge_play_plan(target);
        return Ok(None);
    }
    let dir = TempDirGuard::create(cli.keep)?;

    let media = fetch_merged(cli, ytdlp, spec, target, dir.path())?;
    debug!(path = %media.display(), "merged download ready");

    let ipc_socket = Player::default_ipc_socket_path();
    player.play_from(PlayOptions {
        target: &media.to_string_lossy(),
        extra: &cli.player_args,
        audio: if cli.audio {
            Audio::Only
        } else {
            Audio::WithVideo
        },
        plan: Plan::Execute,
        subtitle: None,
        start_secs,
        ipc_socket: Some(&ipc_socket),
    })
}

#[cfg(test)]
mod tests;
