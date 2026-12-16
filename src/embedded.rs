//! Embedded torrent playback for magnet links, behind the
//! `embedded-torrent` feature (librqbit + tokio): add the magnet to an
//! in-process session, wait for its metadata, serve the chosen file to
//! the player from a localhost HTTP range server, and clean up when the
//! player exits. Torrent traffic is gated fail-closed on a VPN
//! interface being up (see [`ensure_vpn`]).
//!
//! When the torrent also carries a subtitle file, it is downloaded
//! fully (size-capped, see `MAX_SUBTITLE_BYTES`) into the session
//! directory and passed to the player as `--sub-file`; any subtitle
//! failure is logged and playback continues without subtitles.
//! Subtitle choice prefers an exact stem match, then a match after
//! stripping a trailing language-tag segment (e.g. `Movie.en.srt`
//! for `Movie.mkv`), otherwise the largest subtitle overall. With a
//! preferred language (`--sub-lang`), exact-stem requested-language
//! and untagged exact matches rank above language-stripped matches
//! (requested language first, then any tag); see [`subtitle::choose_subtitle`].

// Without the engine the pure helpers below are only exercised by
// tests, which would otherwise read as dead code.
#![cfg_attr(
    not(feature = "embedded-torrent"),
    allow(
        dead_code,
        reason = "without the engine the pure helpers are only exercised by tests"
    )
)]

mod magnet;
mod pick;
mod range;
mod session;
/// Pure subtitle selection (see the module docs); `pub(crate)` so the
/// VISTORA subtitle service can reuse [`subtitle::subtitle_lang_tag`]
/// read-only instead of replicating the tag parse.
pub(crate) mod subtitle;
mod subtitle_pick;
mod vpn;

pub(crate) use magnet::parse_magnet;
pub(crate) use pick::TorrentFile;
pub(crate) use session::{
    EmbeddedOutcome, MagnetPlayOptions, MagnetServeOptions, play_magnet, serve_magnet,
};
#[cfg(feature = "vistora")]
pub(crate) use session::{
    LiveTorrentStats, ServeSubtitleOptions, ServedMagnet, serve_magnet_subtitled,
};
pub(crate) use vpn::VpnPolicy;
pub(crate) use vpn::{ensure_vpn, list_interfaces, vpn_present};
