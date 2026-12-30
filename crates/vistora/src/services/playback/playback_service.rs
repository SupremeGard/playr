use std::thread;

use playr::backend::cli::Cli;

mod attempts;
mod download_source;
mod magnet;
mod requests;
mod serve;
mod title_hits;

#[cfg(test)]
mod tests;

pub(crate) use download_source::resolve_download_source;
pub(crate) use requests::{
    LiveStatsCell, PlayRequest, PlaybackEvent, PlaybackOutcome, ServeCancel, ServeCloseHandle,
    ServeFailure, ServeFailureKind, ServeOutcome, ServeRoute, ServeTitleRequest,
    serve_title_request_for_media, start_args, tv_episode_coordinates,
};
pub(crate) use serve::serve_title;

pub(crate) fn max_remote_video_limit_label() -> String {
    playr::backend::media_limit::format_limit(playr::backend::media_limit::MAX_REMOTE_VIDEO_BYTES)
}

#[must_use]
fn cli_for_request(request: &PlayRequest) -> Cli {
    Cli {
        command: None,
        target: Some(request.target.clone()),
        player: request.player.clone().unwrap_or_else(|| "vlc".to_string()),
        quality: request
            .quality_cap
            .and_then(playr::backend::media::Height::new),
        season: None,
        episode: None,
        next: false,
        continue_playback: false,
        audio: false,
        download: false,
        to: None,
        print_url: false,
        serve: false,
        list_formats: false,
        pipe: false,
        no_ytdlp: false,
        no_search: false,
        no_library: false,
        no_torrent: false,
        allow_adult: false,
        library: Vec::new(),
        keep: false,
        dry_run: false,
        verbose: 0,
        ytdlp_args: Vec::new(),
        cookies: None,
        ytdlp_bin: request
            .ytdlp_bin
            .clone()
            .unwrap_or_else(|| "yt-dlp".to_string()),
        vpn_iface: request.vpn_iface.clone(),
        allow_no_vpn: request.vpn_policy == playr::backend::embedded::VpnPolicy::AllowNoVpn,
        torrent_file: None,
        sub_lang: request.subtitle_lang.clone(),
        sub_pick: None,
        player_args: request.start_position_secs.map_or_else(Vec::new, |secs| {
            start_args(request.player.as_deref().unwrap_or("vlc"), secs)
        }),
        profile: request.profile.clone(),
    }
}

fn playback_outcome(result: playr::backend::Result<()>) -> PlaybackOutcome {
    match result {
        Ok(()) => PlaybackOutcome::Finished,
        Err(error @ playr::backend::error::Error::PlayerMissing(_)) => {
            PlaybackOutcome::PlayerMissing(error.to_string())
        }
        Err(error) => PlaybackOutcome::Failed(error.to_string()),
    }
}

pub(crate) fn play(request: PlayRequest, on_done: impl FnOnce(PlaybackEvent) + Send + 'static) {
    thread::spawn(move || {
        let title = request.title.clone();
        let cli = cli_for_request(&request);
        let outcome = playback_outcome(playr::backend::run(&cli));
        on_done(PlaybackEvent::Finished { title, outcome });
    });
}
