#[cfg(any(feature = "frontend-api", test))]
pub(super) mod download;
mod helpers;
#[cfg(test)]
mod loopback_tests;
mod probe;
mod selection;
mod setup;
mod subtitle;
#[cfg(test)]
mod tests;

use super::{EmbeddedSession, MagnetPlayOptions};
use crate::embedded::vpn::VpnWatch;
use crate::error::Result;
use crate::player::Player;

use helpers::cleanup_failed_setup;
#[cfg(test)]
use helpers::{TestMetadataTimeout, TestServerSetupFailure};
use setup::{
    SetupInput, StartResources, create_runtime_and_dir, ensure_preflight, setup_session,
    start_server_and_session,
};

pub(super) fn start_embedded(
    magnet: &str,
    infohash: &str,
    opts: &MagnetPlayOptions<'_>,
    include_subtitles: bool,
    player: Option<&Player>,
) -> Result<EmbeddedSession> {
    let keep = opts.keep;

    let vpn_protection = ensure_preflight(opts, player)?;
    let vpn = VpnWatch::new(opts.vpn_iface, vpn_protection.clone());
    let (runtime, handle, dir) = create_runtime_and_dir(infohash)?;
    let input = SetupInput::new(
        magnet,
        opts,
        dir.clone(),
        include_subtitles,
        player.is_some(),
    );
    let setup_result = handle.block_on(async move { setup_session(input).await });
    let artifacts = match setup_result {
        Ok(artifacts) => artifacts,
        Err(error) => return Err(cleanup_failed_setup(runtime, handle, &dir, keep, error)),
    };
    start_server_and_session(
        StartResources {
            runtime,
            handle,
            dir,
            keep,
            vpn,
            vpn_protection,
        },
        artifacts,
    )
}
