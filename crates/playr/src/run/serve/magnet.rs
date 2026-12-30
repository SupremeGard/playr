use crate::cli::Cli;
use crate::embedded::{ParsedMagnet, VpnPolicy};
use crate::error::{Error, Result};
use crate::player::{Audio, BuildOptions, Player};
use crate::util::describe;

use super::{SignalWait, ensure_serve_supported, print_serve_lines};

const fn allow_no_vpn_applies(cli: &Cli) -> bool {
    cli.allow_no_vpn && !cli.next && !cli.continue_playback
}

const fn vpn_policy(cli: &Cli) -> VpnPolicy {
    if allow_no_vpn_applies(cli) {
        VpnPolicy::AllowNoVpn
    } else {
        VpnPolicy::Required
    }
}

struct DryRunPreview {
    summary: String,
    url: String,
}

impl DryRunPreview {
    fn new(
        parsed: Option<&ParsedMagnet>,
        file_hint: Option<&str>,
        sub_lang: Option<&str>,
        sub_pick: Option<usize>,
    ) -> Self {
        let parsed_name = parsed.and_then(|parsed| parsed.name.as_deref());
        let name = parsed_name.unwrap_or("magnet link");
        let file = parsed_name.map_or_else(
            || "file".to_string(),
            |name| crate::search::percent_encode(&name.replace('/', " "), false),
        );
        let hint_suffix =
            file_hint.map_or_else(String::new, |hint| format!(" file matching \"{hint}\""));
        let sub_suffix = sub_lang.map_or_else(String::new, |lang| format!(" subtitles: {lang}"));
        let sub_pick_suffix = match sub_pick {
            Some(0) => " no subtitles".to_string(),
            Some(n) => format!(" subtitle #{n}"),
            None => String::new(),
        };
        let summary = format!(
            "embedded torrent (librqbit): magnet \"{name}\"{hint_suffix}{sub_suffix}{sub_pick_suffix}"
        );
        Self {
            summary,
            url: format!("http://127.0.0.1:0/{file}"),
        }
    }
}

pub(in crate::run) struct MagnetRequest<'a> {
    pub(in crate::run) cli: &'a Cli,
    pub(in crate::run) player: &'a Player,
    pub(in crate::run) target: &'a str,
    pub(in crate::run) season: Option<u32>,
    pub(in crate::run) episode: Option<u32>,
    pub(in crate::run) file_hint: Option<&'a str>,
    pub(in crate::run) sub_lang: Option<&'a str>,
    pub(in crate::run) sub_pick: Option<usize>,
    pub(in crate::run) start_secs: Option<u64>,
}

pub(in crate::run) fn magnet(
    request: &MagnetRequest<'_>,
) -> Result<crate::embedded::EmbeddedOutcome> {
    let cli = request.cli;
    let player = request.player;
    let target = request.target;
    let season = request.season;
    let episode = request.episode;
    let file_hint = request.file_hint;
    let sub_lang = request.sub_lang;
    let sub_pick = request.sub_pick;
    let start_secs = request.start_secs;
    if cli.print_url || cli.list_formats || cli.download {
        return Err(Error::MagnetFlagsUnsupported);
    }

    let parsed = crate::embedded::parse_magnet(target).ok();

    if cli.dry_run {
        let preview = DryRunPreview::new(parsed.as_ref(), file_hint, sub_lang, sub_pick);
        println!("{}", preview.summary);
        println!(
            "{}",
            describe(&player.build_from(BuildOptions {
                target: &preview.url,
                extra: &cli.player_args,
                audio: if cli.audio {
                    Audio::Only
                } else {
                    Audio::WithVideo
                },
                subtitle: None,
                start_secs,
                ipc_socket: None,
            }))
        );
        return Ok(crate::embedded::EmbeddedOutcome {
            position_secs: None,
            subtitle_pref: None,
        });
    }

    #[cfg(feature = "embedded-torrent")]
    {
        let parsed = crate::embedded::parse_magnet(target)?;
        let policy = vpn_policy(cli);
        crate::embedded::play_magnet(
            player,
            target,
            &parsed.infohash,
            &crate::embedded::MagnetPlayOptions {
                player_args: &cli.player_args,
                audio: if cli.audio {
                    Audio::Only
                } else {
                    Audio::WithVideo
                },
                season,
                episode,
                file_hint,
                sub_lang,
                sub_pick,
                keep: cli.keep,
                start_secs,
                initial_peers: None,
                discovery: crate::embedded::TorrentDiscoveryConfig::public_in(
                    crate::history::state_dir_for_profile_slug(cli.profile.as_deref()),
                ),
                download_limit_bps: None,
                upload_limit_bps: None,
                vpn_iface: cli.vpn_iface.as_deref(),
                vpn_policy: policy,
            },
        )
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        crate::embedded::parse_magnet(target)?;
        let policy = vpn_policy(cli);
        crate::embedded::ensure_vpn(cli.vpn_iface.as_deref(), policy)?;
        let _ = (season, episode);
        Err(Error::EmbeddedTorrentDisabled)
    }
}

pub(in crate::run) struct ServeMagnetRequest<'a> {
    pub(in crate::run) cli: &'a Cli,
    pub(in crate::run) target: &'a str,
    pub(in crate::run) season: Option<u32>,
    pub(in crate::run) episode: Option<u32>,
    pub(in crate::run) file_hint: Option<&'a str>,
    pub(in crate::run) sub_lang: Option<&'a str>,
    pub(in crate::run) sub_pick: Option<usize>,
}

pub(super) fn serve_magnet_run(
    request: &ServeMagnetRequest<'_>,
    signals: &mut SignalWait,
) -> Result<()> {
    let cli = request.cli;
    let target = request.target;
    let season = request.season;
    let episode = request.episode;
    let file_hint = request.file_hint;
    let sub_lang = request.sub_lang;
    let sub_pick = request.sub_pick;
    ensure_serve_supported(cli, None)?;

    let parsed = crate::embedded::parse_magnet(target).ok();

    if cli.dry_run {
        let preview = DryRunPreview::new(parsed.as_ref(), file_hint, sub_lang, sub_pick);
        println!(
            "{} (serve mode: subtitle download skipped)",
            preview.summary
        );
        println!("serve {} and wait for SIGTERM/SIGINT", preview.url);
        return Ok(());
    }

    let parsed = crate::embedded::parse_magnet(target)?;
    let policy = vpn_policy(cli);
    #[cfg(not(feature = "embedded-torrent"))]
    crate::embedded::ensure_vpn(cli.vpn_iface.as_deref(), policy)?;
    let served = crate::embedded::serve_magnet(
        target,
        &parsed.infohash,
        &crate::embedded::MagnetServeOptions {
            season,
            episode,
            file_hint,
            keep: cli.keep,
            vpn_iface: cli.vpn_iface.as_deref(),
            vpn_policy: policy,
            discovery: crate::embedded::TorrentDiscoveryConfig::public_in(
                crate::history::state_dir_for_profile_slug(cli.profile.as_deref()),
            ),
        },
    )?;
    close_after_serving(
        served,
        |served| {
            print_serve_lines(served.url())?;
            crate::embedded::wait_served_vpn(
                crate::embedded::SERVED_VPN_RECHECK_INTERVAL,
                |interval| signals.wait_for(interval),
                || served.recheck_vpn(),
            )
        },
        crate::embedded::ServedMagnet::close,
    )
}

pub(super) fn close_after_serving<T, S>(
    served: S,
    serve: impl FnOnce(&S) -> T,
    close: impl FnOnce(S),
) -> T {
    let result = serve(&served);
    close(served);
    result
}

pub(in crate::run) fn serve_magnet(request: &ServeMagnetRequest<'_>) -> Result<()> {
    let mut signals = SignalWait::new()?;
    serve_magnet_run(request, &mut signals)
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::*;

    const MAGNET: &str = "magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel";

    fn cli_from(args: &[&str]) -> Cli {
        Cli::parse_from(std::iter::once("playr").chain(args.iter().copied()))
    }

    #[test]
    fn vpn_policy_maps_allow_no_vpn_flag() {
        assert_eq!(vpn_policy(&cli_from(&[MAGNET])), VpnPolicy::Required);
        assert_eq!(
            vpn_policy(&cli_from(&["--allow-no-vpn", MAGNET])),
            VpnPolicy::AllowNoVpn
        );
    }

    #[test]
    fn next_and_continue_force_required_vpn_policy() {
        for flag in ["--next", "--continue"] {
            let cli = cli_from(&["--allow-no-vpn", flag]);
            assert!(cli.allow_no_vpn, "{flag}");
            assert_eq!(
                vpn_policy(&cli),
                VpnPolicy::Required,
                "{flag} must require a VPN even with --allow-no-vpn"
            );
        }
    }

    #[test]
    fn dry_run_preview_formats_summary_and_loopback_url() {
        let parsed = crate::embedded::parse_magnet(MAGNET).ok();
        let preview = DryRunPreview::new(parsed.as_ref(), Some("S01E03"), Some("en"), Some(2));
        assert_eq!(
            preview.summary,
            "embedded torrent (librqbit): magnet \"Sintel\" file matching \"S01E03\" subtitles: en subtitle #2"
        );
        assert_eq!(preview.url, "http://127.0.0.1:0/Sintel");

        let fallback = DryRunPreview::new(None, None, None, None);
        assert_eq!(
            fallback.summary,
            "embedded torrent (librqbit): magnet \"magnet link\""
        );
        assert_eq!(fallback.url, "http://127.0.0.1:0/file");

        let parsed = ParsedMagnet {
            infohash: "a779fa758f2229586eebc2e5960eb32fe5659596".to_string(),
            name: Some("My/Film".to_string()),
        };
        let preview = DryRunPreview::new(Some(&parsed), None, None, Some(0));
        assert_eq!(
            preview.summary,
            "embedded torrent (librqbit): magnet \"My/Film\" no subtitles"
        );
        assert_eq!(preview.url, "http://127.0.0.1:0/My%20Film");

        let literal = ParsedMagnet {
            infohash: "a779fa758f2229586eebc2e5960eb32fe5659596".to_string(),
            name: Some("magnet link".to_string()),
        };
        let preview = DryRunPreview::new(Some(&literal), None, None, None);
        assert_eq!(
            preview.summary,
            "embedded torrent (librqbit): magnet \"magnet link\""
        );
        assert_eq!(preview.url, "http://127.0.0.1:0/magnet%20link");
    }

    #[cfg(not(feature = "embedded-torrent"))]
    #[test]
    fn no_engine_magnet_and_serve_keep_vpn_gate_before_disabled_error() {
        let player = Player::parse("fake-player").expect("player parses");
        let required = cli_from(&["--vpn-iface", "definitely-absent0", MAGNET]);
        let play_request = MagnetRequest {
            cli: &required,
            player: &player,
            target: MAGNET,
            season: None,
            episode: None,
            file_hint: None,
            sub_lang: None,
            sub_pick: None,
            start_secs: None,
        };
        let error = magnet(&play_request).expect_err("required VPN must fail first");
        assert!(matches!(error, Error::TorrentVpnDown { .. }), "{error:?}");
        let serve_request = ServeMagnetRequest {
            cli: &required,
            target: MAGNET,
            season: None,
            episode: None,
            file_hint: None,
            sub_lang: None,
            sub_pick: None,
        };
        let error = serve_magnet(&serve_request).expect_err("required VPN must fail first");
        assert!(matches!(error, Error::TorrentVpnDown { .. }), "{error:?}");

        let allowed = cli_from(&[
            "--allow-no-vpn",
            "--vpn-iface",
            "definitely-absent0",
            MAGNET,
        ]);
        let play_request = MagnetRequest {
            cli: &allowed,
            ..play_request
        };
        let error = magnet(&play_request).expect_err("no-engine play must stay disabled");
        assert!(matches!(error, Error::EmbeddedTorrentDisabled), "{error:?}");
        let serve_request = ServeMagnetRequest {
            cli: &allowed,
            ..serve_request
        };
        let error = serve_magnet(&serve_request).expect_err("no-engine serve must stay disabled");
        assert!(matches!(error, Error::EmbeddedTorrentDisabled), "{error:?}");
    }
}
