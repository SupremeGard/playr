//! Embedded torrent playback for magnet links, behind the
//! `embedded-torrent` feature (librqbit + tokio): add the magnet to an
//! in-process session, wait for its metadata, serve the chosen file to
//! the player from a localhost HTTP range server, and clean up when the
//! player exits. Torrent traffic is gated fail-closed on a VPN
//! interface being present (see [`ensure_vpn`]).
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
//! (requested language first, then any tag); see [`choose_subtitle`].

// Without the engine the pure helpers below are only exercised by
// tests, which would otherwise read as dead code.
#![cfg_attr(not(feature = "embedded-torrent"), allow(dead_code))]

use std::path::PathBuf;

use tracing::{debug, warn};

use crate::error::{Error, Result};
use crate::player::Player;

/// Seconds to wait for a subtitle file before playing without it.
pub(crate) const SUBTITLE_TIMEOUT_SECS: u64 = 30;

/// Seconds to wait for torrent metadata (peers serving the info dict).
/// Matches the old external backend's rationale: a copy nobody seeds
/// any more must fail in bounded time so `find` can move to the next.
pub(crate) const METADATA_TIMEOUT_SECS: u64 = 120;

/// Longest HTTP request head the range server will read, in bytes.
const MAX_HEAD_BYTES: usize = 8192;
/// Streaming chunk size between the torrent engine and the player socket.
const CHUNK_BYTES: usize = 64 * 1024;
/// Largest subtitle downloaded for `--sub-file`, in bytes (16 MiB).
/// Real subtitle files are a few hundred KiB at most; anything bigger
/// is not a subtitle worth blocking playback on.
const MAX_SUBTITLE_BYTES: u64 = 16 * 1024 * 1024;

/// Interfaces that count as "a VPN is up" when no name is configured.
const DEFAULT_VPN_IFACES: &[&str] = &["tun0", "tun1", "wg0", "wg1", "tailscale0"];

/// One file inside a torrent, as [`choose_file`] sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TorrentFile {
    /// Index of the file within the torrent (its `file_id` for streaming).
    pub id: usize,
    /// Path relative to the torrent root (lossy UTF-8).
    pub name: String,
    /// Length in bytes.
    pub len: u64,
}

/// The bits of a magnet a caller needs before any torrent is added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedMagnet {
    /// Infohash string, used to name the session directory.
    pub infohash: String,
    /// Display name (`dn=`) when the magnet carries one.
    pub name: Option<String>,
}

/// Parse and validate a magnet link offline (no network, no session).
///
/// # Errors
///
/// Returns [`Error::InvalidMagnet`] when the link does not parse or
/// carries no BitTorrent v1 infohash.
pub(crate) fn parse_magnet(magnet: &str) -> Result<ParsedMagnet> {
    #[cfg(feature = "embedded-torrent")]
    {
        let parsed = librqbit::Magnet::parse(magnet).map_err(|e| Error::InvalidMagnet {
            detail: e.to_string(),
        })?;
        let infohash = parsed
            .as_id20()
            .map(|hash| hash.as_string())
            .ok_or_else(|| Error::InvalidMagnet {
                detail: "magnet link has no BitTorrent v1 infohash".to_string(),
            })?;
        Ok(ParsedMagnet {
            infohash,
            name: parsed.name,
        })
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        // Without the engine there is no parser to borrow; validate
        // the infohash shape (40 hex or 32 base32) and decode `dn=`
        // the way the real parser does, because playback is refused
        // with `EmbeddedTorrentDisabled` before anything is added.
        let hash = magnet
            .split("xt=urn:btih:")
            .nth(1)
            .and_then(|rest| rest.split('&').next())
            .filter(|hash| {
                (hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
                    || (hash.len() == 32
                        && hash
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() && !matches!(b, b'0' | b'8' | b'9')))
            })
            .ok_or_else(|| Error::InvalidMagnet {
                detail: "magnet link has no valid BitTorrent v1 infohash".to_string(),
            })?;
        let name = magnet
            .split("dn=")
            .nth(1)
            .and_then(|rest| rest.split('&').next())
            .map(|raw| {
                let mut decoded = Vec::with_capacity(raw.len());
                let bytes = raw.as_bytes();
                let mut i = 0;
                while i < bytes.len() {
                    match bytes[i] {
                        b'+' => {
                            decoded.push(b' ');
                            i += 1;
                        }
                        b'%' if i + 2 < bytes.len() => {
                            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                                decoded.push(byte);
                                i += 3;
                            } else {
                                decoded.push(bytes[i]);
                                i += 1;
                            }
                        }
                        byte => {
                            decoded.push(byte);
                            i += 1;
                        }
                    }
                }
                String::from_utf8_lossy(&decoded).into_owned()
            });
        Ok(ParsedMagnet {
            infohash: hash.to_string(),
            name,
        })
    }
}

/// Whether a VPN interface is present among `ifaces`.
///
/// A configured `wanted` name wins and must match exactly; otherwise
/// any of the usual tunnel names (`tun0`/`tun1`, `wg0`/`wg1`,
/// `tailscale0`, and numbered `tun<N>`/`wg<N>` beyond those) counts.
#[must_use]
pub(crate) fn vpn_present(ifaces: &[String], wanted: Option<&str>) -> bool {
    if let Some(wanted) = wanted {
        return ifaces.iter().any(|iface| iface == wanted);
    }
    ifaces.iter().any(|iface| {
        DEFAULT_VPN_IFACES.contains(&iface.as_str())
            || numbered_tunnel(iface, "tun")
            || numbered_tunnel(iface, "wg")
    })
}

fn numbered_tunnel(iface: &str, prefix: &str) -> bool {
    iface
        .strip_prefix(prefix)
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

/// Names of the network interfaces on this machine (`/sys/class/net`).
#[must_use]
#[cfg_attr(
    not(target_os = "linux"),
    expect(
        clippy::missing_const_for_fn,
        reason = "non-Linux body is a trivial empty-Vec stub; the Linux body reads /sys/class/net"
    )
)]
pub(crate) fn list_interfaces() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        match std::fs::read_dir("/sys/class/net") {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect(),
            Err(error) => {
                debug!(%error, "could not list /sys/class/net; assuming no VPN interface");
                Vec::new()
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

/// The fail-closed VPN gate: refuse to add any torrent unless a VPN
/// interface is present, unless the caller explicitly bypassed it.
///
/// # Errors
///
/// Returns [`Error::TorrentVpnDown`] (a usage error: no copy can work,
/// so `find` treats it as fatal rather than trying the next hit).
pub(crate) fn ensure_vpn(wanted: Option<&str>, allow_no_vpn: bool) -> Result<()> {
    if allow_no_vpn {
        warn!("--allow-no-vpn given: starting torrent traffic without a VPN interface check");
        return Ok(());
    }
    if vpn_present(&list_interfaces(), wanted) {
        Ok(())
    } else {
        Err(Error::TorrentVpnDown {
            wanted: wanted.map_or_else(|| DEFAULT_VPN_IFACES.join("/"), ToOwned::to_owned),
        })
    }
}

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "ogv", "avi", "mov", "flv", "wmv", "ts", "m2ts", "mpg", "mpeg",
];

fn is_video(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        VIDEO_EXTENSIONS
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

/// Why [`choose_file`] could not pick a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileChoiceError {
    /// A `--torrent-file` hint was given but matched no playable
    /// video file (it matched nothing, or only non-video files).
    HintNotFound,
    /// The torrent carries no playable video file at all.
    NoPlayableFile,
}

/// Index (into `files`) of the file to play. Preference order, each
/// tier taking the largest file (ties: smallest index):
/// (1) when `hint` is set, the largest video whose relative path
/// contains the hint (substring, case-insensitive) — a hint that
/// matches no video is [`FileChoiceError::HintNotFound`], never a
/// fall-through to the later tiers;
/// (2) the requested episode's file when season/episode were asked
/// for and one matches;
/// (3) the largest playable video file.
///
/// # Errors
///
/// Returns [`FileChoiceError::HintNotFound`] / [`FileChoiceError::NoPlayableFile`]
/// as described above; the caller maps them to the public errors.
pub(crate) fn choose_file(
    files: &[TorrentFile],
    season: Option<u32>,
    episode: Option<u32>,
    hint: Option<&str>,
) -> Result<usize, FileChoiceError> {
    let videos: Vec<usize> = files
        .iter()
        .enumerate()
        .filter(|(_, file)| is_video(&file.name))
        .map(|(index, _)| index)
        .collect();
    let largest = |candidates: &[usize]| {
        candidates
            .iter()
            .copied()
            .max_by_key(|&index| (files[index].len, std::cmp::Reverse(index)))
    };
    if let Some(hint) = hint {
        let needle = hint.to_lowercase();
        let matching: Vec<usize> = videos
            .iter()
            .copied()
            .filter(|&index| files[index].name.to_lowercase().contains(&needle))
            .collect();
        return largest(&matching).ok_or(FileChoiceError::HintNotFound);
    }
    if videos.is_empty() {
        return Err(FileChoiceError::NoPlayableFile);
    }
    if let Some(wanted_season) = season {
        let matching: Vec<usize> = videos
            .iter()
            .copied()
            .filter(|&index| {
                let info = crate::release::parse(&files[index].name);
                info.season == Some(wanted_season)
                    && episode.is_none_or(|wanted| {
                        info.episode == Some(wanted)
                            || matches!(
                                (info.episode, info.episode_end),
                                (Some(start), Some(end)) if (start..=end).contains(&wanted)
                            )
                    })
            })
            .collect();
        if let Some(pick) = largest(&matching) {
            return Ok(pick);
        }
    }
    largest(&videos).ok_or(FileChoiceError::NoPlayableFile)
}

const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "sub"];

fn basename(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

fn file_extension(name: &str) -> Option<&str> {
    basename(name).rsplit_once('.').map(|(_, ext)| ext)
}

fn is_subtitle(name: &str) -> bool {
    file_extension(name).is_some_and(|ext| {
        SUBTITLE_EXTENSIONS
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

/// Stem of a torrent file name: its basename with only the final
/// extension stripped (so `Movie.en.srt` stems to `Movie.en`).
fn file_stem(name: &str) -> &str {
    let base = basename(name);
    base.rsplit_once('.').map_or(base, |(stem, _)| stem)
}

/// Whether a dot-separated segment has language-tag shape: 2-3 ASCII
/// letters, optionally followed by `-` and exactly 2 ASCII letters
/// (e.g. `en`, `eng`, `pt-BR`).
fn is_language_tag(segment: &str) -> bool {
    let (primary, region) = match segment.split_once('-') {
        Some((primary, region)) => (primary, Some(region)),
        None => (segment, None),
    };
    let primary_ok =
        (2..=3).contains(&primary.len()) && primary.bytes().all(|b| b.is_ascii_alphabetic());
    let region_ok = region
        .is_none_or(|region| region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic()));
    primary_ok && region_ok
}

/// Trailing `.<lang>` segment of a stem, when it has language-tag
/// shape and stripping it would not empty the stem: `(base, lang)`.
fn trailing_lang_segment(stem: &str) -> Option<(&str, &str)> {
    let (base, lang) = stem.rsplit_once('.')?;
    (!base.is_empty() && is_language_tag(lang)).then_some((base, lang))
}

/// Canonical form of a language tag: primary subtag lowercased,
/// region subtag uppercased (`EN` -> `en`, `pt-br` -> `pt-BR`).
/// Returns `None` when the segment is not language-tag shaped.
fn normalize_language_tag(segment: &str) -> Option<String> {
    if !is_language_tag(segment) {
        return None;
    }
    match segment.split_once('-') {
        Some((primary, region)) => Some(format!(
            "{}-{}",
            primary.to_ascii_lowercase(),
            region.to_ascii_uppercase()
        )),
        None => Some(segment.to_ascii_lowercase()),
    }
}

/// Comparison key for a language tag: the whole tag lowercased, so
/// `en-US`, `EN-us` and the requested `en-us` all compare equal.
fn lang_tag_compare_key(tag: &str) -> String {
    tag.trim().to_ascii_lowercase()
}

/// Language tag of a subtitle (or any) file name: its trailing
/// dot-segment when language-tag shaped, in canonical form (see
/// [`normalize_language_tag`]), e.g. `Movie.EN.srt` -> `en` and
/// `Movie.en-us.srt` -> `en-US`. `None` for untagged names and for
/// names that are only a tag (`en.srt`), mirroring
/// [`subtitle_stem_key`].
#[must_use]
pub(crate) fn subtitle_lang_tag(name: &str) -> Option<String> {
    let stem = file_stem(name);
    let (_, lang) = trailing_lang_segment(stem)?;
    normalize_language_tag(lang)
}

/// Comparison key for subtitle matching: the basename with its final
/// extension stripped, and then a single trailing `.<lang>` segment
/// stripped when that segment has language-tag shape (see
/// [`is_language_tag`]). So `Movie.en.srt` and `Movie.mkv` share the
/// key `Movie`, and `Movie.2024.en.srt` keys to `Movie.2024`. Only
/// one segment is stripped, and never when doing so would empty the
/// stem (a name that is only a language tag, e.g. `en.srt`, keeps
/// its stem).
#[must_use]
pub(crate) fn subtitle_stem_key(name: &str) -> String {
    let stem = file_stem(name);
    match trailing_lang_segment(stem) {
        Some((base, _)) => base.to_string(),
        None => stem.to_string(),
    }
}

/// Lowercased, filesystem-safe extension for saving a downloaded
/// subtitle (`subtitle.<ext>`); falls back to `srt`.
fn subtitle_extension(name: &str) -> String {
    let ext: String = file_extension(name)
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    if ext.is_empty() {
        "srt".to_string()
    } else {
        ext
    }
}

/// Indices (into `files`) of the subtitle files among `files`
/// (`.srt`/`.vtt`/`.ass`/`.sub`, case-insensitive).
#[must_use]
pub(crate) fn subtitle_candidates(files: &[TorrentFile]) -> Vec<usize> {
    files
        .iter()
        .enumerate()
        .filter(|(_, file)| is_subtitle(&file.name))
        .map(|(index, _)| index)
        .collect()
}

/// Index (into `files`) of the subtitle to use alongside the chosen
/// video named `chosen_video_name`. Preference order, each tier
/// taking the largest file (ties: smallest index):
///
/// Without `preferred_lang`: (1) a subtitle whose basename stem
/// (extension stripped only) matches the video's,
/// case-insensitively; (2) a subtitle whose [`subtitle_stem_key`]
/// matches the video's key (so a language-tagged `Movie.en.srt`
/// matches `Movie.mkv`); (3) the largest subtitle overall.
///
/// With `preferred_lang` (matched case-insensitively against the
/// subtitle's [`subtitle_lang_tag`]): (1) exact stem match carrying
/// the requested language tag; (2) exact stem match, untagged;
/// (3) language-stripped stem match carrying the requested tag;
/// (4) language-stripped stem match with any tag; (5) the largest
/// subtitle overall. Note tier (2) outranks tier (3): an untagged
/// exact `Movie.srt` beats `Movie.en.srt` for `--sub-lang en`.
///
/// `None` when the torrent carries no subtitle.
#[must_use]
pub(crate) fn choose_subtitle(
    files: &[TorrentFile],
    chosen_video_name: &str,
    preferred_lang: Option<&str>,
) -> Option<usize> {
    let candidates = subtitle_candidates(files);
    if candidates.is_empty() {
        return None;
    }
    let largest = |pool: &[usize]| {
        pool.iter()
            .copied()
            .max_by_key(|&index| (files[index].len, std::cmp::Reverse(index)))
    };
    let video_stem = file_stem(chosen_video_name);
    let is_exact = |index: usize| file_stem(&files[index].name).eq_ignore_ascii_case(video_stem);
    let is_requested = |index: usize, wanted_key: &str| {
        subtitle_lang_tag(&files[index].name)
            .is_some_and(|tag| lang_tag_compare_key(&tag) == wanted_key)
    };

    if let Some(preferred) = preferred_lang {
        let wanted_key = lang_tag_compare_key(preferred);
        // (1) exact stem + requested lang tag.
        let tier: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&index| is_exact(index) && is_requested(index, &wanted_key))
            .collect();
        if let Some(pick) = largest(&tier) {
            return Some(pick);
        }
        // (2) exact stem, untagged.
        let tier: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&index| is_exact(index) && subtitle_lang_tag(&files[index].name).is_none())
            .collect();
        if let Some(pick) = largest(&tier) {
            return Some(pick);
        }
        // (3) language-stripped stem match + requested lang tag;
        // (4) language-stripped stem match, any tag.
        let video_key = subtitle_stem_key(chosen_video_name);
        let stem_matching: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&index| subtitle_stem_key(&files[index].name).eq_ignore_ascii_case(&video_key))
            .collect();
        let tier: Vec<usize> = stem_matching
            .iter()
            .copied()
            .filter(|&index| is_requested(index, &wanted_key))
            .collect();
        if let Some(pick) = largest(&tier) {
            return Some(pick);
        }
        if let Some(pick) = largest(&stem_matching) {
            return Some(pick);
        }
        // (5) largest subtitle overall.
        return largest(&candidates);
    }

    let exact: Vec<usize> = candidates
        .iter()
        .copied()
        .filter(|&index| is_exact(index))
        .collect();
    if let Some(pick) = largest(&exact) {
        return Some(pick);
    }
    let video_key = subtitle_stem_key(chosen_video_name);
    let lang_matching: Vec<usize> = candidates
        .iter()
        .copied()
        .filter(|&index| subtitle_stem_key(&files[index].name).eq_ignore_ascii_case(&video_key))
        .collect();
    largest(&lang_matching).or_else(|| largest(&candidates))
}

/// Outcome of parsing one `Range:` header against a file length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ByteRange {
    /// No (or unusable) range: serve the whole file with `200`.
    Full,
    /// Inclusive `start..=end` slice: serve with `206`.
    Partial { start: u64, end: u64 },
    /// Range outside the file or malformed: answer `416`.
    Invalid,
}

/// Parse a single-range `bytes=` header. Suffix ranges (`bytes=-N`)
/// mean the last `N` bytes; open ranges run to the end of the file.
#[must_use]
pub(crate) fn parse_range(header: Option<&str>, len: u64) -> ByteRange {
    let Some(header) = header else {
        return ByteRange::Full;
    };
    let Some(spec) = header.trim().strip_prefix("bytes=") else {
        return ByteRange::Invalid;
    };
    if spec.contains(',') {
        return ByteRange::Invalid;
    }
    let Some((start_text, end_text)) = spec.split_once('-') else {
        return ByteRange::Invalid;
    };
    let (start_text, end_text) = (start_text.trim(), end_text.trim());
    if start_text.is_empty() {
        // Suffix range: the last N bytes.
        let Ok(suffix) = end_text.parse::<u64>() else {
            return ByteRange::Invalid;
        };
        if suffix == 0 || len == 0 {
            return ByteRange::Invalid;
        }
        let start = len.saturating_sub(suffix);
        return ByteRange::Partial {
            start,
            end: len - 1,
        };
    }
    let Ok(start) = start_text.parse::<u64>() else {
        return ByteRange::Invalid;
    };
    if start >= len {
        return ByteRange::Invalid;
    }
    if end_text.is_empty() {
        return ByteRange::Partial {
            start,
            end: len - 1,
        };
    }
    let Ok(end) = end_text.parse::<u64>() else {
        return ByteRange::Invalid;
    };
    if end < start {
        return ByteRange::Invalid;
    }
    ByteRange::Partial {
        start,
        end: end.min(len - 1),
    }
}

/// Extract `(method, range header)` from an HTTP request head.
#[must_use]
pub(crate) fn parse_request_head(head: &str) -> Option<(String, Option<String>)> {
    let mut lines = head.lines();
    let request_line = lines.next()?;
    let method = request_line.split_whitespace().next()?.to_string();
    let range = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("range")
            .then(|| value.trim().to_string())
    });
    Some((method, range))
}

/// Session directory for one torrent: `<temp>/playr-torrent/<infohash>`.
#[must_use]
pub(crate) fn session_dir(infohash: &str) -> PathBuf {
    std::env::temp_dir().join("playr-torrent").join(infohash)
}

/// Play a magnet with the embedded engine and block until the player
/// exits. The caller has already validated the magnet and passed the
/// VPN gate; dry-run never reaches here.
///
/// # Errors
///
/// Returns [`Error::EmbeddedTorrentDisabled`] without the
/// `embedded-torrent` feature, [`Error::TorrentMetadataTimeout`] when
/// no peer serves the metadata in time, [`Error::TorrentNoPlayableFile`]
/// when the torrent carries no video file,
/// [`Error::TorrentFileNotFound`] when a `--torrent-file` hint matches
/// no video file, and [`Error::TorrentFailed`]
/// for session/stream failures; player failures propagate unchanged.
#[allow(
    clippy::missing_const_for_fn,
    reason = "const-eligible only in the no-engine build, where it just returns the disabled error"
)]
pub(crate) fn play_magnet(
    player: &Player,
    magnet: &str,
    infohash: &str,
    opts: &MagnetPlayOptions<'_>,
) -> Result<Option<u64>> {
    #[cfg(feature = "embedded-torrent")]
    {
        play_embedded(player, magnet, infohash, opts)
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        let _ = (player, magnet, infohash, opts);
        Err(Error::EmbeddedTorrentDisabled)
    }
}

/// Playback choices threaded from the CLI into [`play_magnet`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct MagnetPlayOptions<'a> {
    /// Extra arguments appended to the player command.
    pub player_args: &'a [String],
    /// Play only the audio track.
    pub audio: bool,
    /// Requested season, when picking a file from a pack.
    pub season: Option<u32>,
    /// Requested episode, when picking a file from a pack.
    pub episode: Option<u32>,
    /// `--torrent-file` hint: play the largest video whose path
    /// contains this text (case-insensitive); beats episode/largest.
    pub file_hint: Option<&'a str>,
    /// Preferred subtitle language (`--sub-lang`), when given.
    pub sub_lang: Option<&'a str>,
    /// Keep the session directory after playback.
    pub keep: bool,
    /// Resume position in seconds, when continuing a previous viewing.
    pub start_secs: Option<u64>,
}

#[cfg(feature = "embedded-torrent")]
#[expect(
    clippy::too_many_lines,
    reason = "one linear playback flow: session setup, range server, player, cleanup"
)]
fn play_embedded(
    player: &Player,
    magnet: &str,
    infohash: &str,
    opts: &MagnetPlayOptions<'_>,
) -> Result<Option<u64>> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let MagnetPlayOptions {
        player_args,
        audio,
        season,
        episode,
        file_hint,
        sub_lang,
        keep,
        start_secs,
    } = *opts;

    player.ensure_installed()?;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::TorrentFailed {
            detail: format!("could not start torrent runtime: {e}"),
        })?;
    let handle = runtime.handle().clone();
    let dir = session_dir(infohash);
    std::fs::create_dir_all(&dir).map_err(|source| Error::TempDir {
        path: dir.clone(),
        source,
    })?;

    let magnet = magnet.to_string();
    let setup_dir = dir.clone();
    let (session, torrent, chosen, subtitle_path) = handle.block_on(async move {
        let session = librqbit::Session::new_with_opts(
            setup_dir.clone(),
            librqbit::SessionOptions {
                persistence: None,
                disable_dht_persistence: true,
                ..Default::default()
            },
        )
        .await
        .map_err(|e| Error::TorrentFailed {
            detail: format!("torrent session failed: {e:#}"),
        })?;
        let added = session
            .add_torrent(
                librqbit::AddTorrent::from_url(magnet),
                Some(librqbit::AddTorrentOptions {
                    output_folder: Some(setup_dir.to_string_lossy().into_owned()),
                    overwrite: true,
                    ..Default::default()
                }),
            )
            .await
            .map_err(|e| {
                // add_torrent parses the magnet internally; a failure
                // here on a pre-validated link is an engine failure.
                Error::TorrentFailed {
                    detail: format!("could not add torrent: {e:#}"),
                }
            })?;
        let torrent = added.into_handle().ok_or_else(|| Error::TorrentFailed {
            detail: "torrent was not added as a managed torrent".to_string(),
        })?;
        match tokio::time::timeout(
            Duration::from_secs(METADATA_TIMEOUT_SECS),
            torrent.wait_until_initialized(),
        )
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                return Err(Error::TorrentFailed {
                    detail: format!("torrent metadata failed: {e:#}"),
                });
            }
            Err(_) => return Err(Error::TorrentMetadataTimeout),
        }
        let files: Vec<TorrentFile> = torrent
            .with_metadata(|meta| {
                meta.file_infos
                    .iter()
                    .enumerate()
                    .map(|(id, info)| TorrentFile {
                        id,
                        name: info.relative_filename.to_string_lossy().into_owned(),
                        len: info.len,
                    })
                    .collect()
            })
            .map_err(|e| Error::TorrentFailed {
                detail: format!("could not list torrent files: {e:#}"),
            })?;
        let index = choose_file(&files, season, episode, file_hint).map_err(|error| match error {
            FileChoiceError::HintNotFound => Error::TorrentFileNotFound {
                // Invariant: HintNotFound is only returned for Some(hint).
                hint: file_hint.unwrap_or_default().to_string(),
            },
            FileChoiceError::NoPlayableFile => Error::TorrentNoPlayableFile,
        })?;
        debug!(file = %files[index].name, bytes = files[index].len, "torrent file chosen");
        // Subtitles are best-effort: pick/download before consuming
        // the file list, and never fail playback over them.
        let subtitle =
            choose_subtitle(&files, &files[index].name, sub_lang)
                .map(|sub_index| files[sub_index].clone());
        let chosen = files
            .into_iter()
            .nth(index)
            .ok_or_else(|| Error::TorrentFailed {
                detail: "chosen torrent file vanished from the file list".to_string(),
            })?;
        let subtitle_path = match subtitle {
            Some(subtitle) => {
                debug!(file = %subtitle.name, bytes = subtitle.len, "torrent subtitle chosen");
                // Bounded: a piece-starved subtitle must not delay playback
                // forever; on timeout we simply play without it.
                if let Ok(path) = tokio::time::timeout(
                    Duration::from_secs(SUBTITLE_TIMEOUT_SECS),
                    download_subtitle(torrent.clone(), &subtitle, &setup_dir),
                )
                .await
                {
                    path
                } else {
                    debug!(file = %subtitle.name, secs = SUBTITLE_TIMEOUT_SECS, "subtitle download timed out; playing without it");
                    None
                }
            }
            None => None,
        };
        Ok((session, torrent, chosen, subtitle_path))
    })?;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(Error::Io)?;
    listener.set_nonblocking(true).map_err(Error::Io)?;
    let port = listener.local_addr().map_err(Error::Io)?.port();
    let filename = PathBuf::from(&chosen.name).file_name().map_or_else(
        || "media".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let url = format!(
        "http://127.0.0.1:{port}/{}",
        crate::search::percent_encode(&filename, false)
    );
    eprintln!("playr: streaming \"{filename}\" from the embedded torrent engine");

    let shutdown = Arc::new(AtomicBool::new(false));
    let server = {
        let shutdown = Arc::clone(&shutdown);
        let handle = handle.clone();
        let torrent = Arc::clone(&torrent);
        let file_id = chosen.id;
        let file_len = chosen.len;
        std::thread::spawn(move || {
            while !shutdown.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let handle = handle.clone();
                        let torrent = Arc::clone(&torrent);
                        std::thread::spawn(move || {
                            serve_connection(stream, &handle, &torrent, file_id, file_len);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(e) => {
                        debug!(%e, "torrent range server accept failed");
                        break;
                    }
                }
            }
        })
    };

    let ipc_socket = Player::default_ipc_socket_path();
    let result = player.play_from(
        &url,
        player_args,
        audio,
        false,
        subtitle_path.as_deref(),
        start_secs,
        Some(&ipc_socket),
    );

    shutdown.store(true, Ordering::Relaxed);
    let _ = server.join();
    handle.block_on(async move {
        session.stop().await;
    });
    if !keep {
        if let Err(error) = std::fs::remove_dir_all(&dir) {
            debug!(path = %dir.display(), %error, "could not remove torrent session directory");
        }
    }
    result
}

/// Download one subtitle file in full, via a fresh managed-torrent
/// stream (as in [`serve_connection`]), to `dir/subtitle.<ext>`.
/// Capped at [`MAX_SUBTITLE_BYTES`]; every failure is `debug!`-logged
/// and yields `None` so playback continues without subtitles.
#[cfg(feature = "embedded-torrent")]
async fn download_subtitle(
    // `stream()` takes the `Arc` by value, like `serve_connection`.
    torrent: std::sync::Arc<librqbit::ManagedTorrent>,
    subtitle: &TorrentFile,
    dir: &std::path::Path,
) -> Option<PathBuf> {
    use tokio::io::AsyncReadExt as _;

    if subtitle.len > MAX_SUBTITLE_BYTES {
        debug!(
            file = %subtitle.name,
            bytes = subtitle.len,
            cap = MAX_SUBTITLE_BYTES,
            "subtitle exceeds size cap; playing without it"
        );
        return None;
    }
    let mut stream = match torrent.stream(subtitle.id) {
        Ok(stream) => stream,
        Err(error) => {
            debug!(%error, file = %subtitle.name, "could not open subtitle stream; playing without it");
            return None;
        }
    };
    let mut bytes: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; CHUNK_BYTES];
    loop {
        // Stop one byte past the cap so an oversized/misreported
        // stream is detected rather than trusted.
        let budget = (MAX_SUBTITLE_BYTES + 1).saturating_sub(bytes.len() as u64);
        if budget == 0 {
            break;
        }
        let want = usize::try_from(budget.min(chunk.len() as u64)).unwrap_or(chunk.len());
        match stream.read(&mut chunk[..want]).await {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(error) => {
                debug!(%error, file = %subtitle.name, "subtitle download failed; playing without it");
                return None;
            }
        }
    }
    if bytes.len() as u64 > MAX_SUBTITLE_BYTES {
        debug!(
            file = %subtitle.name,
            bytes = bytes.len(),
            cap = MAX_SUBTITLE_BYTES,
            "subtitle exceeds size cap; playing without it"
        );
        return None;
    }
    let path = dir.join(format!("subtitle.{}", subtitle_extension(&subtitle.name)));
    match tokio::fs::write(&path, &bytes).await {
        Ok(()) => {
            debug!(path = %path.display(), bytes = bytes.len(), "subtitle downloaded");
            Some(path)
        }
        Err(error) => {
            debug!(%error, path = %path.display(), "could not write subtitle; playing without it");
            None
        }
    }
}

#[cfg(feature = "embedded-torrent")]
fn serve_connection(
    mut stream: std::net::TcpStream,
    handle: &tokio::runtime::Handle,
    torrent: &std::sync::Arc<librqbit::ManagedTorrent>,
    file_id: usize,
    file_len: u64,
) {
    use std::io::{Read as _, Write as _};
    use std::time::Duration;

    use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};

    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut head = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        if head.len() >= MAX_HEAD_BYTES || head.ends_with(b"\r\n\r\n") {
            break;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => head.extend_from_slice(&chunk[..n]),
            Err(_) => return,
        }
    }
    let head_text = String::from_utf8_lossy(&head);
    let Some((method, range_header)) = parse_request_head(&head_text) else {
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    if method != "GET" && method != "HEAD" {
        let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    let (status, start, end) = match parse_range(range_header.as_deref(), file_len) {
        ByteRange::Full => ("200 OK", 0, file_len),
        ByteRange::Partial { start, end } => ("206 Partial Content", start, end + 1),
        ByteRange::Invalid => {
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{file_len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            );
            return;
        }
    };
    let length = end.saturating_sub(start);
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n"
    );
    if status.starts_with("206") {
        use std::fmt::Write as _;
        let _ = write!(
            response,
            "Content-Range: bytes {start}-{}/{file_len}\r\n",
            end - 1
        );
    }
    response.push_str("\r\n");
    if stream.write_all(response.as_bytes()).is_err() {
        return;
    }
    if method == "HEAD" || length == 0 {
        return;
    }
    let torrent = torrent.clone();
    let handle = handle.clone();
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    handle.block_on(async move {
        let mut file_stream = match torrent.stream(file_id) {
            Ok(stream) => stream,
            Err(e) => {
                debug!(%e, "could not open torrent stream");
                return;
            }
        };
        if start > 0 {
            if let Err(e) = file_stream.seek(std::io::SeekFrom::Start(start)).await {
                debug!(%e, "torrent stream seek failed");
                return;
            }
        }
        let mut remaining = length;
        let mut buf = vec![0u8; CHUNK_BYTES];
        while remaining > 0 {
            let want = usize::try_from(remaining.min(buf.len() as u64)).unwrap_or(buf.len());
            match file_stream.read(&mut buf[..want]).await {
                Ok(0) => break,
                Ok(n) => {
                    if writer.write_all(&buf[..n]).is_err() {
                        break;
                    }
                    remaining -= n as u64;
                }
                Err(e) => {
                    debug!(%e, "torrent stream read failed");
                    break;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(ifaces: &[&str]) -> Vec<String> {
        ifaces.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn vpn_present_honours_a_configured_name_over_the_defaults() {
        assert!(vpn_present(&names(&["myvpn"]), Some("myvpn")));
        assert!(!vpn_present(&names(&["tun0"]), Some("myvpn")));
        assert!(!vpn_present(&names(&[]), Some("wg0")));
    }

    #[test]
    fn vpn_present_defaults_to_the_usual_tunnel_names() {
        for iface in ["tun0", "tun1", "wg0", "wg1", "tailscale0", "tun2", "wg7"] {
            assert!(vpn_present(&names(&[iface]), None), "{iface}");
        }
        for iface in ["eth0", "wlan0", "lo", "docker0", "tun", "wgx"] {
            assert!(!vpn_present(&names(&[iface]), None), "{iface}");
        }
        assert!(!vpn_present(&names(&[]), None));
    }

    #[test]
    fn range_parsing_covers_full_open_ended_bounded_and_suffix() {
        assert_eq!(parse_range(None, 1000), ByteRange::Full);
        assert_eq!(
            parse_range(Some("bytes=100-"), 1000),
            ByteRange::Partial {
                start: 100,
                end: 999
            }
        );
        assert_eq!(
            parse_range(Some("bytes=100-199"), 1000),
            ByteRange::Partial {
                start: 100,
                end: 199
            }
        );
        assert_eq!(
            parse_range(Some("bytes=-100"), 1000),
            ByteRange::Partial {
                start: 900,
                end: 999
            }
        );
        // End past EOF clamps; suffix longer than the file takes it all.
        assert_eq!(
            parse_range(Some("bytes=900-5000"), 1000),
            ByteRange::Partial {
                start: 900,
                end: 999
            }
        );
        assert_eq!(
            parse_range(Some("bytes=-5000"), 1000),
            ByteRange::Partial { start: 0, end: 999 }
        );
    }

    #[test]
    fn range_parsing_rejects_out_of_range_and_malformed_headers() {
        assert_eq!(parse_range(Some("bytes=1000-"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=200-100"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=-0"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=0-"), 0), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=abc-def"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=0-1,3-4"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("items=0-1"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=100"), 1000), ByteRange::Invalid);
    }

    #[test]
    fn request_head_yields_method_and_range_case_insensitively() {
        let head = "GET /Sintel.mkv HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=10-20\r\n\r\n";
        let (method, range) = parse_request_head(head).expect("request line");
        assert_eq!(method, "GET");
        assert_eq!(range.as_deref(), Some("bytes=10-20"));

        let (method, range) = parse_request_head("HEAD /x HTTP/1.1\r\n\r\n").expect("request line");
        assert_eq!(method, "HEAD");
        assert_eq!(range, None);
        assert_eq!(parse_request_head(""), None);
    }

    fn file(id: usize, name: &str, len: u64) -> TorrentFile {
        TorrentFile {
            id,
            name: name.to_string(),
            len,
        }
    }

    #[test]
    fn choose_file_prefers_the_requested_episode_then_the_largest_video() {
        let files = vec![
            file(0, "Show.S01E01.1080p.mkv", 900),
            file(1, "Show.S01E02.1080p.mkv", 300),
            file(2, "Show.S01E02.720p.mp4", 800),
            file(3, "Show.S01E02.srt", 5000),
            file(4, "poster.jpg", 9999),
        ];
        // Episode asked: largest file *for that episode*, subs ignored.
        assert_eq!(choose_file(&files, Some(1), Some(2), None), Ok(2));
        // Season only: largest in the season.
        assert_eq!(choose_file(&files, Some(1), None, None), Ok(0));
        // No request: largest video overall.
        assert_eq!(choose_file(&files, None, None, None), Ok(0));
        // Unknown episode: falls back to the largest video.
        assert_eq!(choose_file(&files, Some(1), Some(9), None), Ok(0));
    }

    #[test]
    fn choose_file_handles_ranges_and_unplayable_torrents() {
        let files = vec![
            file(0, "Show.S01E02-E03.mkv", 100),
            file(1, "readme.txt", 10),
        ];
        assert_eq!(choose_file(&files, Some(1), Some(3), None), Ok(0));
        assert_eq!(choose_file(&files, Some(2), Some(1), None), Ok(0));
        let subs_only = vec![file(0, "movie.srt", 100), file(1, "cover.jpg", 100)];
        assert_eq!(
            choose_file(&subs_only, None, None, None),
            Err(FileChoiceError::NoPlayableFile)
        );
        assert_eq!(
            choose_file(&[], None, None, None),
            Err(FileChoiceError::NoPlayableFile)
        );
    }

    #[test]
    fn choose_file_hint_beats_episode_and_largest() {
        let files = vec![
            file(0, "Show.S01E01.1080p.mkv", 900),
            file(1, "Show.S01E02.1080p.mkv", 300),
            file(2, "Show.S01E02.720p.mp4", 800),
            file(3, "Show.S01E02.srt", 5000),
        ];
        // Hint wins over both the episode tier and the largest-tier
        // fallback for an unknown episode.
        assert_eq!(choose_file(&files, Some(1), Some(2), Some("720p")), Ok(2));
        assert_eq!(choose_file(&files, Some(1), Some(9), Some("e01")), Ok(0));
        // Case-insensitive substring over the full relative path,
        // directories included.
        let nested = vec![
            file(0, "Season 1/Show.S01E01.mkv", 900),
            file(1, "Extras/Show.Trailer.mkv", 100),
        ];
        assert_eq!(choose_file(&nested, None, None, Some("EXTRAS/")), Ok(1));
        // Multiple hint matches: largest wins, ties smallest index.
        let multi = vec![
            file(0, "a/movie.mkv", 100),
            file(1, "b/movie.mkv", 300),
            file(2, "c/movie.mkv", 300),
            file(3, "d/other.mkv", 9999),
        ];
        assert_eq!(choose_file(&multi, None, None, Some("movie")), Ok(1));
    }

    #[test]
    fn choose_file_hint_matching_no_video_is_hint_not_found() {
        let files = vec![
            file(0, "Show.S01E01.mkv", 900),
            file(1, "Show.S01E02.srt", 5000),
            file(2, "poster.jpg", 10),
        ];
        // The hint matches only a non-video file: no playable pick,
        // and no fall-through to the episode/largest tiers.
        assert_eq!(
            choose_file(&files, Some(1), Some(1), Some("S01E02")),
            Err(FileChoiceError::HintNotFound)
        );
        assert_eq!(
            choose_file(&files, None, None, Some("absent")),
            Err(FileChoiceError::HintNotFound)
        );
        assert_eq!(
            choose_file(&[], None, None, Some("x")),
            Err(FileChoiceError::HintNotFound)
        );
        // The caller-side mapping: HintNotFound becomes the public
        // structured error carrying the hint.
        let public = match choose_file(&files, None, None, Some("S01E02")) {
            Err(FileChoiceError::HintNotFound) => Error::TorrentFileNotFound {
                hint: "S01E02".to_string(),
            },
            other => panic!("expected HintNotFound, got {other:?}"),
        };
        assert_eq!(
            public.to_string(),
            "torrent failed: no file matching \"S01E02\" in this torrent"
        );
        assert!(!public.is_usage());
    }

    #[test]
    fn choose_subtitle_prefers_stem_match_over_larger_unrelated_sub() {
        let files = vec![
            file(0, "Movie.2024.1080p.mkv", 900),
            file(1, "Movie.2024.1080p.srt", 10),
            file(2, "Other.Movie.2024.srt", 5000),
            file(3, "notes.txt", 9999),
        ];
        // Same stem (extension stripped, case-insensitive) wins even
        // though the unrelated subtitle is far larger.
        assert_eq!(
            choose_subtitle(&files, "Movie.2024.1080p.mkv", None),
            Some(1)
        );
        assert_eq!(
            choose_subtitle(&files, "movie.2024.1080P.MKV", None),
            Some(1)
        );
        // Basename compare: directories on either side are ignored.
        let nested = vec![
            file(0, "subs/movie.2024.1080p.VTT", 10),
            file(1, "video/Movie.2024.1080p.mkv", 900),
        ];
        assert_eq!(
            choose_subtitle(&nested, "video/Movie.2024.1080p.mkv", None),
            Some(0)
        );
        // The language-suffix case now lives in the stem-key tier
        // below; it no longer falls back to the largest subtitle.
        let lang = vec![
            file(0, "Movie.en.srt", 10),
            file(1, "Other.srt", 5000),
            file(2, "Movie.mkv", 900),
        ];
        assert_eq!(choose_subtitle(&lang, "Movie.mkv", None), Some(0));
    }

    #[test]
    fn subtitle_stem_key_strips_one_trailing_language_tag() {
        assert_eq!(subtitle_stem_key("Movie.en.srt"), "Movie");
        assert_eq!(subtitle_stem_key("Movie.en-US.srt"), "Movie");
        assert_eq!(subtitle_stem_key("Movie.eng.srt"), "Movie");
        assert_eq!(subtitle_stem_key("Movie.pt-BR.srt"), "Movie");
        assert_eq!(subtitle_stem_key("subs/Movie.EN.vtt"), "Movie");
        assert_eq!(subtitle_stem_key("Movie.2024.en.srt"), "Movie.2024");
        assert_eq!(subtitle_stem_key("My.Movie.1080p.en.srt"), "My.Movie.1080p");
        // No language tag: the stem itself (final extension stripped).
        assert_eq!(subtitle_stem_key("Movie.mkv"), "Movie");
        assert_eq!(subtitle_stem_key("Movie.2024.srt"), "Movie.2024");
        assert_eq!(subtitle_stem_key("My.Movie.1080p.mkv"), "My.Movie.1080p");
        // Not language-tag shape: 1 or 4+ letters, digits, a longer
        // region, or a second hyphen all keep the segment.
        assert_eq!(subtitle_stem_key("Movie.e.srt"), "Movie.e");
        assert_eq!(subtitle_stem_key("Movie.engl.srt"), "Movie.engl");
        assert_eq!(subtitle_stem_key("Movie.e1.srt"), "Movie.e1");
        assert_eq!(subtitle_stem_key("Movie.en-USA.srt"), "Movie.en-USA");
        assert_eq!(subtitle_stem_key("Movie.en-US-x.srt"), "Movie.en-US-x");
        // A name that is only a language tag is never emptied, and
        // only one segment is stripped.
        assert_eq!(subtitle_stem_key("en.srt"), "en");
        assert_eq!(subtitle_stem_key(".en.srt"), ".en");
        assert_eq!(subtitle_stem_key("Movie.fr.en.srt"), "Movie.fr");
        assert_eq!(subtitle_stem_key("noext"), "noext");
    }

    #[test]
    fn choose_subtitle_prefers_language_tag_match_over_larger_unrelated() {
        // `Movie.en.srt` beats an unrelated far larger subtitle.
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.en.srt", 10),
            file(2, "Other.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", None), Some(1));
        // Region and three-letter tags match too.
        for name in ["Movie.en-US.srt", "Movie.eng.srt", "Movie.pt-BR.srt"] {
            let files = vec![
                file(0, "Movie.mkv", 900),
                file(1, name, 10),
                file(2, "Other.srt", 5000),
            ];
            assert_eq!(
                choose_subtitle(&files, "Movie.mkv", None),
                Some(1),
                "{name}"
            );
        }
        // Year-bearing stems: `Movie.2024.en.srt` keys to `Movie.2024`.
        let year = vec![
            file(0, "Movie.2024.mkv", 900),
            file(1, "Movie.2024.en.srt", 10),
            file(2, "Other.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&year, "Movie.2024.mkv", None), Some(1));
        // Dotted video stems: `My.Movie.1080p.en.srt` keys to the
        // video stem `My.Movie.1080p`.
        let dotted = vec![
            file(0, "My.Movie.1080p.mkv", 900),
            file(1, "My.Movie.1080p.en.srt", 10),
            file(2, "My.Movie.720p.en.srt", 5000),
        ];
        assert_eq!(
            choose_subtitle(&dotted, "My.Movie.1080p.mkv", None),
            Some(1)
        );
    }

    #[test]
    fn choose_subtitle_tier_order_exact_then_language_then_largest() {
        // Both language-tagged: largest wins within the tier.
        let both_lang = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.en.srt", 100),
            file(2, "Movie.fr.srt", 300),
            file(3, "Other.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&both_lang, "Movie.mkv", None), Some(2));
        // An exact stem match still beats a larger language match.
        let exact = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.srt", 10),
            file(2, "Movie.en.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&exact, "Movie.mkv", None), Some(1));
        // Equal sizes within a tier: smallest index wins.
        let tied = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.en.srt", 300),
            file(2, "Movie.fr.srt", 300),
        ];
        assert_eq!(choose_subtitle(&tied, "Movie.mkv", None), Some(1));
        // A language tag on the video side keys the same way.
        let video_lang = vec![file(0, "Movie.en.srt", 10), file(1, "Other.srt", 5000)];
        assert_eq!(choose_subtitle(&video_lang, "Movie.en.mkv", None), Some(0));
        // No exact or language match: largest subtitle overall.
        let none_match = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Other.en.srt", 10),
            file(2, "Another.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&none_match, "Movie.mkv", None), Some(2));
    }

    #[test]
    fn subtitle_lang_tag_extracts_and_normalizes_the_trailing_tag() {
        assert_eq!(subtitle_lang_tag("Movie.en.srt").as_deref(), Some("en"));
        assert_eq!(subtitle_lang_tag("Movie.EN.srt").as_deref(), Some("en"));
        assert_eq!(subtitle_lang_tag("Movie.eng.srt").as_deref(), Some("eng"));
        assert_eq!(
            subtitle_lang_tag("Movie.en-US.srt").as_deref(),
            Some("en-US")
        );
        assert_eq!(
            subtitle_lang_tag("Movie.en-us.srt").as_deref(),
            Some("en-US")
        );
        assert_eq!(
            subtitle_lang_tag("subs/Movie.PT-br.VTT").as_deref(),
            Some("pt-BR")
        );
        assert_eq!(
            subtitle_lang_tag("Movie.2024.en.srt").as_deref(),
            Some("en")
        );
        // Untagged, non-tag segments, and a name that is only a tag.
        assert_eq!(subtitle_lang_tag("Movie.srt"), None);
        assert_eq!(subtitle_lang_tag("Movie.2024.srt"), None);
        assert_eq!(subtitle_lang_tag("Movie.engl.srt"), None);
        assert_eq!(subtitle_lang_tag("en.srt"), None);
        assert_eq!(subtitle_lang_tag("noext"), None);
        // Comparison keys lowercase the whole (canonical) tag.
        for tag in ["en-US", "EN-us", "en-us"] {
            assert_eq!(lang_tag_compare_key(tag), "en-us");
        }
        assert_eq!(
            lang_tag_compare_key(&subtitle_lang_tag("Movie.EN-US.srt").expect("tag")),
            lang_tag_compare_key("en-us")
        );
    }

    #[test]
    fn choose_subtitle_with_preferred_lang_follows_the_tier_table() {
        // (1) exact stem + requested tag beats everything smaller.
        // The video stem itself ends in `.en`, so the exact-stem
        // subtitle carrying `en` is this tier.
        let tier1 = vec![
            file(0, "Movie.en.srt", 10),
            file(1, "Movie.fr.srt", 5000),
            file(2, "Other.srt", 9000),
        ];
        assert_eq!(choose_subtitle(&tier1, "Movie.en.mkv", Some("en")), Some(0));
        // (2) exact untagged beats (3) language-stripped requested:
        // `Movie.srt` wins over the far larger `Movie.en.srt`.
        let tier2 = vec![file(0, "Movie.srt", 10), file(1, "Movie.en.srt", 5000)];
        assert_eq!(choose_subtitle(&tier2, "Movie.mkv", Some("en")), Some(0));
        // (3) language-stripped requested beats (4) other-lang stem
        // matches even when they are larger.
        let tier3 = vec![
            file(0, "Movie.pt.srt", 5000),
            file(1, "Movie.en.srt", 10),
            file(2, "Other.srt", 9000),
        ];
        assert_eq!(choose_subtitle(&tier3, "Movie.mkv", Some("en")), Some(1));
        // (4) requested absent: any-tag stem match, largest in tier.
        let tier4 = vec![
            file(0, "Movie.fr.srt", 100),
            file(1, "Movie.pt.srt", 300),
            file(2, "Other.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&tier4, "Movie.mkv", Some("en")), Some(1));
        // (5) requested present but on unrelated stems only:
        // falls back to the largest subtitle overall.
        let tier5 = vec![
            file(0, "Another.en.srt", 10),
            file(1, "Other.srt", 5000),
            file(2, "Third.pt.srt", 100),
        ];
        assert_eq!(choose_subtitle(&tier5, "Movie.mkv", Some("en")), Some(1));
        // Within a requested tier, largest wins; ties: smallest index.
        let tied = vec![
            file(0, "Movie.en.srt", 300),
            file(1, "Movie.EN.ass", 300),
            file(2, "Movie.fr.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&tied, "Movie.mkv", Some("en")), Some(0));
    }

    #[test]
    fn choose_subtitle_preferred_lang_matches_case_and_region_variants() {
        // Region variants match case-insensitively on both sides.
        for (name, wanted) in [
            ("Movie.pt-BR.srt", "pt-BR"),
            ("Movie.PT-br.srt", "pt-BR"),
            ("Movie.pt-br.srt", "PT-BR"),
            ("Movie.EN-us.srt", "en-US"),
            ("Movie.en-US.srt", "EN-us"),
            ("Movie.eng.srt", "ENG"),
        ] {
            let files = vec![
                file(0, "Movie.fr.srt", 5000),
                file(1, name, 10),
                file(2, "Other.srt", 9000),
            ];
            assert_eq!(
                choose_subtitle(&files, "Movie.mkv", Some(wanted)),
                Some(1),
                "{name} wanted {wanted}"
            );
        }
        // A bare language does not match a region-tagged file as the
        // requested tag, but tier (4) still picks it over unrelated.
        let files = vec![file(0, "Movie.en-US.srt", 10), file(1, "Other.srt", 9000)];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", Some("en")), Some(0));
        // No preference: the requested-language tiers do not apply
        // (largest wins within the stem-key tier).
        let files = vec![file(0, "Movie.en.srt", 10), file(1, "Movie.fr.srt", 5000)];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", None), Some(1));
    }

    #[test]
    fn choose_subtitle_falls_back_to_the_largest_subtitle() {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "a.srt", 100),
            file(2, "b.ass", 300),
            file(3, "c.sub", 200),
            file(4, "d.jpg", 9999),
        ];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", None), Some(2));
        // Among stem matches the largest wins too.
        let multi = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.srt", 100),
            file(2, "movie.ASS", 300),
        ];
        assert_eq!(choose_subtitle(&multi, "Movie.mkv", None), Some(2));
    }

    #[test]
    fn subtitle_candidates_ignores_non_subtitles_and_empty_is_none() {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.SRT", 100),
            file(2, "subs/movie.vtt", 100),
            file(3, "x.ass", 100),
            file(4, "y.sub", 100),
            file(5, "poster.jpg", 100),
            file(6, "notes.txt", 100),
            file(7, "srt", 100),
            file(8, "fake.srt.jpg", 100),
        ];
        assert_eq!(subtitle_candidates(&files), vec![1, 2, 3, 4]);
        assert_eq!(choose_subtitle(&[], "Movie.mkv", None), None);
        let no_subs = vec![file(0, "Movie.mkv", 900), file(1, "poster.jpg", 10)];
        assert_eq!(choose_subtitle(&no_subs, "Movie.mkv", None), None);
        assert_eq!(subtitle_candidates(&no_subs), Vec::<usize>::new());
    }

    #[test]
    fn subtitle_extension_is_lowercased_and_safe() {
        assert_eq!(subtitle_extension("a/b/Movie.SRT"), "srt");
        assert_eq!(subtitle_extension("Movie.en.VTT"), "vtt");
        assert_eq!(subtitle_extension("noext"), "srt");
    }

    #[test]
    fn magnet_parsing_extracts_infohash_and_name() {
        let parsed =
            parse_magnet("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
                .expect("valid magnet");
        assert_eq!(parsed.infohash, "a779fa758f2229586eebc2e5960eb32fe5659596");
        #[cfg(feature = "embedded-torrent")]
        assert_eq!(parsed.name.as_deref(), Some("Sintel"));

        let invalid = parse_magnet("magnet:?xt=urn:btih:deadbeef");
        assert!(
            matches!(invalid, Err(Error::InvalidMagnet { .. })),
            "{invalid:?}"
        );
        let missing = parse_magnet("magnet:?dn=Sintel");
        assert!(
            matches!(missing, Err(Error::InvalidMagnet { .. })),
            "{missing:?}"
        );
    }
}
