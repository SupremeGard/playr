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
#![cfg_attr(not(feature = "embedded-torrent"), allow(dead_code))]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(feature = "embedded-torrent")]
use tracing::debug;
use tracing::warn;

use crate::error::{Error, Result};
use crate::history::SubtitlePref;
use crate::player::Player;

/// Pure subtitle selection (see the module docs); `pub(crate)` so the
/// VISTORA subtitle service can reuse [`subtitle::subtitle_lang_tag`]
/// read-only instead of replicating the tag parse.
pub(crate) mod subtitle;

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
/// A configured `wanted` name wins and must satisfy
/// [`wanted_matches`] (see there for the tightened pinned rule);
/// otherwise any of the usual tunnel names (`tun0`/`tun1`, `wg0`/`wg1`,
/// `tailscale0`, and numbered `tun<N>`/`wg<N>` beyond those) counts,
/// as does a known desktop-VPN adapter name (see
/// [`known_desktop_vpn`]) at any vendor spelling — e.g. Surfshark's
/// `OpenVPN Data Channel Offload for Surfshark` when it is Up.
#[must_use]
pub(crate) fn vpn_present(ifaces: &[String], wanted: Option<&str>) -> bool {
    if let Some(wanted) = wanted {
        return ifaces.iter().any(|iface| wanted_matches(iface, wanted));
    }
    ifaces.iter().any(|iface| {
        DEFAULT_VPN_IFACES.contains(&iface.as_str())
            || numbered_tunnel(iface, "tun")
            || numbered_tunnel(iface, "wg")
            || known_desktop_vpn(iface)
    })
}

/// Whether an adapter *name* belongs to a known desktop VPN product
/// (Surfshark, NordVPN/NordLynx, Mullvad, ProtonVPN, ExpressVPN,
/// WireGuard, OpenVPN, …). Matching is on the compacted lowercase
/// alphanumeric name, so spacing/punctuation variants all count
/// (`WireGuard Tunnel`, `Proton VPN`, `OpenVPN Data Channel Offload
/// for Surfshark`). This is still a *name* heuristic like the
/// `tun*`/`wg*` defaults; on Windows it is paired with the Up-only
/// enumeration in [`list_interfaces`], so a disconnected vendor
/// adapter (which Windows keeps listed) does not satisfy the gate.
fn known_desktop_vpn(iface: &str) -> bool {
    const MARKERS: &[&str] = &[
        "surfshark",
        "nordlynx",
        "nordvpn",
        "mullvad",
        "protonvpn",
        "expressvpn",
        "strongvpn",
        "tunnelbear",
        "vyprvpn",
        "privateinternetaccess",
        "purevpn",
        "windscribe",
        "fastestvpn",
        "privadovpn",
        "openvpn",
        "wireguard",
    ];
    let compact = compact_name(iface);
    MARKERS.iter().any(|marker| compact.contains(marker))
}

/// Whether `iface` satisfies a configured (pinned) `wanted` name.
///
/// Tightened rule (#15): exact match wins, then case-insensitive
/// equality, then *compact* equality (lowercase alphanumeric only, so
/// casing/spacing/punctuation variants of the full name match at any
/// length). Failing that, spaceless prefix/suffix containment counts
/// only when the compact pin is at least 3 bytes long — so
/// `surfshark` matches the `SurfsharkWireGuard` adapter Windows
/// actually creates, and `nordlynx`/`wg0` pins keep working, but a
/// short pin such as `wg` cannot be satisfied by `wg0`. There is no
/// reverse containment (the iface compact *inside* the pin) and no
/// mid-name containment, so a typo'd pin such as `wg0garbage` is not
/// silently satisfied by `wg0`. An empty/whitespace pin never matches
/// (unpinned is `None` at this layer; blank settings are normalised
/// to `None` by callers). The unpinned default matching in
/// [`vpn_present`] is unaffected.
fn wanted_matches(iface: &str, wanted: &str) -> bool {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return false;
    }
    if iface == wanted || iface.eq_ignore_ascii_case(wanted) {
        return true;
    }
    let iface_compact = compact_name(iface);
    let wanted_compact = compact_name(wanted);
    !wanted_compact.is_empty()
        && (iface_compact == wanted_compact
            || (wanted_compact.len() >= 3
                && (iface_compact.starts_with(&wanted_compact)
                    || iface_compact.ends_with(&wanted_compact))))
}

/// Lowercase alphanumeric-only form of an interface name, for
/// spelling-insensitive matching (`WireGuard Tunnel` -> `wireguardtunnel`).
fn compact_name(name: &str) -> String {
    name.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn numbered_tunnel(iface: &str, prefix: &str) -> bool {
    iface
        .strip_prefix(prefix)
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

/// Parse a Linux sysfs `flags` value (`0x1003\n`) and report whether
/// `IFF_UP` (0x1) is set. Returns `None` for empty, non-hex, or
/// overflowing input so callers can fail closed.
fn parse_flags_up(flags: &str) -> Option<bool> {
    let trimmed = flags.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.is_empty() {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|value| value & 0x1 != 0)
}

/// Whether an interface is up from its sysfs `flags`/`operstate`
/// contents. An explicit `operstate` of `up`/`down` wins; any other
/// value (`unknown` is common for tunnels, also blank/missing) falls
/// back to the `IFF_UP` flags bit. Both missing or unparseable fails
/// closed (`false`).
fn iface_up_from(flags: Option<&str>, operstate: Option<&str>) -> bool {
    if let Some(operstate) = operstate {
        let operstate = operstate.trim();
        if operstate.eq_ignore_ascii_case("up") {
            return true;
        }
        if operstate.eq_ignore_ascii_case("down") {
            return false;
        }
    }
    flags.and_then(parse_flags_up).unwrap_or(false)
}

/// Whether the interface `name` under sysfs `root` is up. Unreadable
/// `flags`/`operstate` for the matched interface fails closed.
#[cfg(any(target_os = "linux", test))]
fn iface_is_up_at(root: &std::path::Path, name: &str) -> bool {
    let dir = root.join(name);
    let flags = std::fs::read_to_string(dir.join("flags")).ok();
    let operstate = std::fs::read_to_string(dir.join("operstate")).ok();
    iface_up_from(flags.as_deref(), operstate.as_deref())
}

/// Names of the up interfaces under sysfs `root` (the `/sys/class/net`
/// seam behind [`list_interfaces`], parameterised for tests).
#[cfg(any(target_os = "linux", test))]
fn list_up_interfaces_at(root: &std::path::Path) -> Vec<String> {
    match std::fs::read_dir(root) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                iface_is_up_at(root, &name).then_some(name)
            })
            .collect(),
        Err(error) => {
            tracing::debug!(%error, root = %root.display(), "could not list interfaces; assuming no VPN interface is up");
            Vec::new()
        }
    }
}

/// The Linux VPN gate against a sysfs `root`: a matching interface
/// counts only when it is up (see [`iface_up_from`]).
#[cfg(any(target_os = "linux", test))]
fn vpn_present_linux_at(root: &std::path::Path, wanted: Option<&str>) -> bool {
    vpn_present(&list_up_interfaces_at(root), wanted)
}

/// Names of the up network interfaces on this machine.
///
/// Linux reads `/sys/class/net` and keeps only interfaces that are up
/// (sysfs `operstate`, falling back to the `IFF_UP` flags bit; a
/// present-but-down `tun0` must not satisfy the gate, issue #12);
/// Windows enumerates adapters with their status via PowerShell
/// (`Get-NetAdapter -IncludeHidden`) and keeps only `Up` ones
/// (disconnected desktop-VPN adapters remain listed by Windows and
/// must not satisfy the gate); other platforms have no enumeration
/// and return an empty list. Desktop-VPN adapter names are recognised
/// by [`vpn_present`] when Up, and a specific interface can always be
/// configured as `wanted`; the gate semantics are unchanged (an empty
/// or unmatched list fails closed).
#[must_use]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "windows")),
    allow(
        clippy::missing_const_for_fn,
        reason = "the remaining-platform body is a trivial empty-Vec stub (plus a debug note); the Linux body reads /sys/class/net and the Windows body enumerates adapters via PowerShell"
    )
)]
pub(crate) fn list_interfaces() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        list_up_interfaces_at(std::path::Path::new("/sys/class/net"))
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;

        // CREATE_NO_WINDOW: never flash a PowerShell console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let output = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-NetAdapter -IncludeHidden | ForEach-Object { \"$($_.Name)|$($_.Status)\" }",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        match output {
            Ok(output) if output.status.success() => {
                let text = String::from_utf8_lossy(&output.stdout);
                parse_adapter_names(&text)
            }
            Ok(output) => {
                tracing::debug!(status = %output.status, "powershell adapter enumeration failed; assuming no VPN interface");
                Vec::new()
            }
            Err(error) => {
                tracing::debug!(%error, "could not run powershell to list adapters; assuming no VPN interface");
                Vec::new()
            }
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        tracing::debug!(
            "interface enumeration is not implemented on this platform; assuming no VPN interface"
        );
        Vec::new()
    }
}

/// Parse adapter names from `Get-NetAdapter` output lines formatted
/// `Name|Status`: only adapters whose status is `Up` are kept (a
/// disconnected desktop-VPN TAP/Wintun adapter must not satisfy the
/// gate). Bare names without a `|` are kept for compatibility. Blank
/// lines skipped; duplicates dropped after first occurrence.
#[must_use]
#[cfg_attr(
    not(target_os = "windows"),
    allow(
        dead_code,
        reason = "only the Windows enumeration path calls this outside tests; on other platforms it is exercised by the unit tests"
    )
)]
fn parse_adapter_names(output: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in output.lines() {
        let (name, status) = match line.trim().rsplit_once('|') {
            Some((name, status)) => (name.trim(), Some(status.trim())),
            None => (line.trim(), None),
        };
        let is_up = status.is_none_or(|status| status.eq_ignore_ascii_case("up"));
        if is_up && !name.is_empty() && !names.iter().any(|seen| seen.as_str() == name) {
            names.push(name.to_string());
        }
    }
    names
}

/// The fail-closed VPN gate: refuse to add any torrent unless a VPN
/// interface is up, unless the caller explicitly bypassed it. On
/// Linux the matching interface must be up per sysfs (see
/// [`iface_up_from`]); Windows enumeration already keeps only Up
/// adapters; other platforms enumerate nothing and fail closed. This
/// is a startup check only: there is no mid-stream re-check and no
/// route-metric check, and pinned librqbit 8.1.1 offers no interface
/// binding to pin traffic to the tunnel (see the session site). The
/// engine entry points enforce this themselves at the top of
/// `start_embedded` (issue #16), so callers need not pre-check —
/// production callers keep their pre-check for earlier, clearer
/// failure, and the double check is a cheap interface read.
///
/// # Errors
///
/// Returns [`Error::TorrentVpnDown`] (a usage error: no copy can work,
/// so `find` treats it as fatal rather than trying the next hit).
pub(crate) fn ensure_vpn(wanted: Option<&str>, allow_no_vpn: bool) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        ensure_vpn_linux_at(std::path::Path::new("/sys/class/net"), wanted, allow_no_vpn)
    }
    #[cfg(not(target_os = "linux"))]
    {
        ensure_vpn_with_present(
            wanted,
            allow_no_vpn,
            vpn_present(&list_interfaces(), wanted),
        )
    }
}

/// The VPN gate decision given whether a matching interface is
/// present: the explicit `allow_no_vpn` opt-in bypasses (with a
/// warning), a present interface passes, and anything else fails
/// closed with [`Error::TorrentVpnDown`]. Split from [`ensure_vpn`]
/// so the engine entry points and their tests share one decision.
fn ensure_vpn_with_present(wanted: Option<&str>, allow_no_vpn: bool, present: bool) -> Result<()> {
    if allow_no_vpn {
        warn!("--allow-no-vpn given: starting torrent traffic without a VPN interface check");
        return Ok(());
    }
    if present {
        Ok(())
    } else {
        Err(Error::TorrentVpnDown {
            wanted: wanted.map_or_else(
                || "tun/wg/tailscale/desktop-VPN".to_string(),
                ToOwned::to_owned,
            ),
        })
    }
}

/// The Linux VPN gate against a sysfs `root`: the test seam behind
/// [`ensure_vpn`] (mirroring [`vpn_present_linux_at`], issue #12), so
/// the engine gate can be exercised against a fake `/sys/class/net`
/// without depending on the host's real interfaces.
#[cfg(any(target_os = "linux", test))]
fn ensure_vpn_linux_at(
    root: &std::path::Path,
    wanted: Option<&str>,
    allow_no_vpn: bool,
) -> Result<()> {
    ensure_vpn_with_present(wanted, allow_no_vpn, vpn_present_linux_at(root, wanted))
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

/// File-name tokens advertising a preview/extra rather than the feature
/// itself (a torrent's sample or trailer must not win over the film just
/// because it happens to be the largest video in the pack).
const PREVIEW_TOKENS: &[&str] = &[
    "sample", "samples", "trailer", "trailers", "teaser", "teasers", "proof", "proofs", "preview",
    "previews", "extra", "extras", "bonus", "bonuses", "outtake", "outtakes",
];

/// Whether `token` (already normalised) is release junk that carries no
/// title meaning: a year, a resolution, a codec tag, or an `S01E02` /
/// `1x02`-style episode code. Used only by [`is_preview_name`]'s
/// title-start guard.
fn is_release_junk_token(token: &str) -> bool {
    if token.bytes().all(|byte| byte.is_ascii_digit()) {
        return true;
    }
    if token.len() > 1
        && token.ends_with('p')
        && token[..token.len() - 1]
            .bytes()
            .all(|byte| byte.is_ascii_digit())
    {
        return true;
    }
    // Episode codes survive normalisation as e.g. `s01e02`, `s01`, `e02`.
    let digits_after = |text: &str, prefix_len: usize| {
        let rest = &text[prefix_len..];
        !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit())
    };
    if let Some(rest) = token.strip_prefix('s') {
        if digits_after(token, 1) {
            return true;
        }
        if let Some(episode) = rest.split_once('e') {
            return !episode.0.is_empty()
                && episode.0.bytes().all(|byte| byte.is_ascii_digit())
                && !episode.1.is_empty()
                && episode.1.bytes().all(|byte| byte.is_ascii_digit());
        }
    }
    if token.starts_with('e') && digits_after(token, 1) {
        return true;
    }
    matches!(
        token,
        "480p"
            | "720p"
            | "1080p"
            | "1440p"
            | "2160p"
            | "4k"
            | "uhd"
            | "bluray"
            | "blu"
            | "ray"
            | "brrip"
            | "bdrip"
            | "dvdrip"
            | "webrip"
            | "web"
            | "hdtv"
            | "x264"
            | "x265"
            | "h264"
            | "h265"
            | "hevc"
            | "avc"
            | "aac"
            | "ac3"
            | "dts"
            | "proper"
            | "repack"
            | "internal"
            | "limited"
            | "complete"
    )
}

/// Whether the *base name* of `name` advertises a preview/extra. Tokens are
/// matched whole (after [`crate::util::normalize`]) on the file stem only,
/// never on a directory component. One guard against false positives: when
/// the sole marker is the first token and at least two further title tokens
/// follow it, the marker is read as part of the title itself — so
/// `Trailer Park Boys S01E01.mkv` stays a real episode while
/// `Trailer.mkv`, `Trailer.2024.1080p.mkv` and `Movie.Trailer.mkv` are
/// previews. A genuine film literally titled e.g. `Sample People` is still
/// (mis)classified as a preview; that trade-off is deliberate, as a leading
/// `Sample`/`Trailer` token on a release file is far more often the suffix
/// convention moved to the front than a title.
fn is_preview_name(name: &str) -> bool {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
    let normalized = crate::util::normalize(stem);
    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    let markers: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| PREVIEW_TOKENS.contains(token))
        .map(|(index, _)| index)
        .collect();
    if markers.is_empty() {
        return false;
    }
    if markers == [0] {
        let title_tokens_after = tokens[1..]
            .iter()
            .filter(|token| !is_release_junk_token(token))
            .count();
        if title_tokens_after >= 2 {
            return false;
        }
    }
    true
}

/// Whether serving the chosen torrent file must be refused by the
/// strict adult-content filter: unless the admin env override holds
/// ([`crate::moderation::admin_override`]), the chosen file's name —
/// and the torrent's overall name (`dn=`) when available — must all
/// allow via [`crate::moderation::check`]. Blocked *and* uncertain
/// verdicts refuse (strict family-safe mode). Pure apart from the
/// moderation verdicts themselves, so it is unit-testable.
///
/// Issue #14 extends the inputs beyond the file name and `dn=`:
/// `internal_name` is the torrent's root name from its metadata
/// `info` dict (post-init only — a cleanly named file inside an
/// adult torrent with no `dn=` must still refuse), each entry of
/// `trackers` is checked as a moderation *source* (the slot
/// [`crate::moderation::check`] denylists tracker hosts through),
/// and `subtitle_name` is the chosen subtitle file's name when one
/// has been resolved. The tracker list a magnet session exposes is
/// its magnet `tr=` set (see the call site), so that is the list
/// checked here.
fn chosen_file_blocked(
    name: &str,
    torrent_name: Option<&str>,
    internal_name: Option<&str>,
    trackers: &[String],
    subtitle_name: Option<&str>,
) -> bool {
    chosen_file_blocked_with_override(
        name,
        torrent_name,
        internal_name,
        trackers,
        subtitle_name,
        crate::moderation::admin_override(),
    )
}

/// [`chosen_file_blocked`] over an explicit override flag, so tests
/// can exercise the admin lift without mutating the process env
/// (the [`crate::moderation::is_visible_with_override`] pattern).
fn chosen_file_blocked_with_override(
    name: &str,
    torrent_name: Option<&str>,
    internal_name: Option<&str>,
    trackers: &[String],
    subtitle_name: Option<&str>,
    allow_override: bool,
) -> bool {
    use crate::moderation::Verdict;

    if allow_override {
        return false;
    }
    let mut extra: Vec<&str> = Vec::new();
    extra.extend(torrent_name);
    extra.extend(internal_name);
    extra.extend(subtitle_name);
    if crate::moderation::check(name, &extra, None) != Verdict::Allow {
        return true;
    }
    // Each other name text is also checked as the primary title
    // (preserving the original `dn=` second check exactly, now
    // generalised to the internal/subtitle names): a blank other
    // name is `Uncertain` there and refuses fail-closed.
    if [torrent_name, internal_name, subtitle_name]
        .into_iter()
        .flatten()
        .any(|other| crate::moderation::check(other, &[name], None) != Verdict::Allow)
    {
        return true;
    }
    // Trackers are sources, not title texts: each is checked in the
    // `source` slot so the source denylist applies to its host.
    trackers
        .iter()
        .any(|tracker| crate::moderation::check(name, &extra, Some(tracker)) != Verdict::Allow)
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
/// (3) the largest *real-feature* video: preview/extra-named files
/// (see [`is_preview_name`]) are skipped while any non-preview video
/// exists, so a torrent's big sample/trailer cannot beat the film.
/// No size heuristic is applied beyond "largest within the tier" —
/// short films are legit and name tokens alone decide the tier;
/// (4) the largest playable video overall. Tier (4) is reached only
/// when every video is preview-named, in which case falling back to
/// the largest preview beats failing: the caller still gets a
/// playable file instead of `NoPlayableFile`.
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
    let real_features: Vec<usize> = videos
        .iter()
        .copied()
        .filter(|&index| !is_preview_name(&files[index].name))
        .collect();
    if let Some(pick) = largest(&real_features) {
        return Ok(pick);
    }
    largest(&videos).ok_or(FileChoiceError::NoPlayableFile)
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

/// Process-wide sequence for torrent session dirs: every call claims
/// the next value (mirrors `artwork_service::TEMP_COUNTER`), so two
/// sessions for the same infohash never share a leaf.
static SESSION_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Pure leaf-name construction behind [`session_dir`]:
/// `<infohash>-<pid>-<nanos>-<seq>` (single leaf component).
fn session_leaf_name(infohash: &str, pid: u32, nanos: u128, seq: usize) -> String {
    format!("{infohash}-{pid}-{nanos}-{seq}")
}

/// Session directory for one torrent:
/// `<temp>/playr-torrent/<infohash>-<pid>-<nanos>-<seq>`.
///
/// The `<infohash>-<pid>-` shape keeps the validated infohash hex as
/// the leading component for debuggability (the magnet parser only
/// admits hex/base32 infohashes, so traversal risk is low), while the
/// pid+nanos+counter suffix makes the leaf unpredictable (issue #17,
/// audit §15): the former bare-infohash leaf was predictable on a
/// shared multi-user `/tmp`, where another local user could pre-plant
/// a symlink the session writes (`overwrite: true`) would follow. The
/// suffix pattern mirrors `remux_service::remux_output_path`. Cleanup
/// is unchanged: the returned path is held by the session/`start_embedded`
/// caller and removed on close unless `--keep`.
#[must_use]
pub(crate) fn session_dir(infohash: &str) -> PathBuf {
    let seq = SESSION_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir()
        .join("playr-torrent")
        .join(session_leaf_name(infohash, std::process::id(), nanos, seq))
}

/// Best-effort `0700` on a just-created session leaf dir (Unix).
/// `create_dir_all` cannot set the mode atomically, so this runs right
/// after creation; with the unpredictable leaf name the pre-plant race
/// window is negligible. Assumes a sticky-bit `/tmp` as usual (other
/// users cannot delete/rename our entries; the mode stops them reading
/// inside). Non-Unix: no-op.
fn restrict_dir_perms(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

/// What a magnet play produced that the caller may persist: the
/// playback position reported by the player (for `--continue`
/// resume) and the remembered explicit subtitle preference derived
/// for this play (see [`derive_subtitle_pref`]), when the user's
/// choice is generalizable to later plays of the same title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EmbeddedOutcome {
    /// Playback position in seconds, when the player reported one.
    pub position_secs: Option<u64>,
    /// Explicit subtitle preference to remember, when this play made
    /// an explicit, generalizable choice; `None` records no new
    /// memory (the caller may still carry a remembered pref forward).
    pub subtitle_pref: Option<SubtitlePref>,
}

/// Play a magnet with the embedded engine and block until the player
/// exits. The caller has already validated the magnet; dry-run never
/// reaches here. The VPN gate is self-enforced in `start_embedded`
/// from `opts` (`vpn_iface`/`allow_no_vpn`), before any torrent is
/// added (issue #16) — a caller-side pre-check is welcome but not
/// load-bearing.
///
/// # Errors
///
/// Returns [`Error::EmbeddedTorrentDisabled`] without the
/// `embedded-torrent` feature, [`Error::TorrentVpnDown`] when no VPN
/// interface is up and `allow_no_vpn` is false,
/// [`Error::TorrentMetadataTimeout`] when
/// no peer serves the metadata in time, [`Error::TorrentNoPlayableFile`]
/// when the torrent carries no video file,
/// [`Error::TorrentFileNotFound`] when a `--torrent-file` hint matches
/// no video file, [`Error::SubtitlePickOutOfRange`] when a `--sub-pick`
/// number exceeds the subtitle candidates found, and
/// [`Error::TorrentFailed`] for session/stream failures; player
/// failures propagate unchanged.
#[allow(
    clippy::missing_const_for_fn,
    reason = "const-eligible only in the no-engine build, where it just returns the disabled error"
)]
pub(crate) fn play_magnet(
    player: &Player,
    magnet: &str,
    infohash: &str,
    opts: &MagnetPlayOptions<'_>,
) -> Result<EmbeddedOutcome> {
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

/// Choices threaded from the CLI into [`serve_magnet`]. Subtitle
/// parameters are deliberately absent there: CLI serve mode never
/// downloads a subtitle (no player is launched to consume one), so
/// `--sub-lang` / `--sub-pick` have no effect there. The GUI's
/// integrated serve uses [`serve_magnet_subtitled`] instead, which
/// threads subtitle choices through [`ServeSubtitleOptions`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct MagnetServeOptions<'a> {
    /// Requested season, when picking a file from a pack.
    pub season: Option<u32>,
    /// Requested episode, when picking a file from a pack.
    pub episode: Option<u32>,
    /// `--torrent-file` hint, as in [`MagnetPlayOptions`].
    pub file_hint: Option<&'a str>,
    /// Keep the session directory after the serve wait ends.
    pub keep: bool,
    /// Exact VPN interface name (`--vpn-iface`) for the fail-closed
    /// VPN gate, as in [`MagnetPlayOptions`].
    pub vpn_iface: Option<&'a str>,
    /// Bypass the fail-closed VPN gate (`--allow-no-vpn`), as in
    /// [`MagnetPlayOptions`].
    pub allow_no_vpn: bool,
}

/// A live embedded serve session: the localhost range server is
/// already accepting connections when this is returned, so the caller
/// may print [`ServedMagnet::url`] knowing the URL is live. Dropping
/// via [`ServedMagnet::close`] stops the server/session and purges the
/// session directory unless kept — the same cleanup the player path
/// runs when the player exits.
#[cfg(feature = "embedded-torrent")]
pub(crate) type ServedMagnet = EmbeddedSession;

/// Live torrent stats snapshot for diagnostics (issue #68), copied
/// out of librqbit's `TorrentStats` so no engine types leak to the
/// GUI layer. `live_peers`/`down_mbps`/`up_mbps` are `None` when
/// the torrent is not in the live state (initializing/paused/
/// error) — the counts are then honestly unknown, never zero-filled.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LiveTorrentStats {
    /// Engine state display (`live`, `paused`, `initializing`, …).
    pub state: String,
    /// Bytes downloaded-and-checked so far.
    pub progress_bytes: u64,
    /// Total torrent size in bytes (0 until metadata reports it).
    pub total_bytes: u64,
    /// Bytes uploaded to peers.
    pub uploaded_bytes: u64,
    /// All pieces present.
    pub finished: bool,
    /// Currently-live peers, when the engine reported them.
    pub live_peers: Option<usize>,
    /// Download speed estimate, when live (engine "mbps" field,
    /// displayed by librqbit as MiB/s — see its `Speed` Display).
    pub down_mbps: Option<f64>,
    /// Upload speed estimate, when live.
    pub up_mbps: Option<f64>,
}

/// Serve-mode stub without the engine (see [`serve_magnet`]).
#[cfg(not(feature = "embedded-torrent"))]
pub(crate) struct ServedMagnet {
    url: String,
}

#[cfg(not(feature = "embedded-torrent"))]
impl ServedMagnet {
    /// The (never constructed) serve URL.
    #[must_use]
    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    /// No-op cleanup for the stub.
    pub(crate) fn close(self) {
        drop(self);
    }

    /// The stub never downloads a subtitle.
    #[must_use]
    pub(crate) const fn subtitle_path(&self) -> Option<&std::path::Path> {
        let _ = self;
        None
    }

    /// The stub never resolves a subtitle language.
    #[must_use]
    pub(crate) const fn subtitle_lang(&self) -> Option<&str> {
        let _ = self;
        None
    }

    /// The stub never records a subtitle load error.
    #[must_use]
    pub(crate) const fn subtitle_error(&self) -> Option<&str> {
        let _ = self;
        None
    }

    /// The stub has no engine, hence no live stats (issue #68).
    #[must_use]
    pub(crate) const fn live_stats(&self) -> Option<LiveTorrentStats> {
        let _ = self;
        None
    }
}

/// Start the embedded engine for a magnet and serve the chosen file
/// over localhost *without* launching a player and *without*
/// downloading subtitles. The caller has already validated the magnet;
/// dry-run never reaches here. The VPN gate is self-enforced in
/// `start_embedded` from `opts` (issue #16). Nothing is
/// printed by this function beyond the usual stderr streaming line:
/// the caller owns the stdout line protocol and the signal wait, and
/// must call [`ServedMagnet::close`] when the wait ends.
///
/// # Errors
///
/// Same failures as [`play_magnet`] minus player/subtitle-pick errors
/// (serve mode resolves no subtitle, so `--sub-pick` cannot be out of
/// range there).
#[allow(
    clippy::missing_const_for_fn,
    reason = "const-eligible only in the no-engine build, where it just returns the disabled error"
)]
pub(crate) fn serve_magnet(
    magnet: &str,
    infohash: &str,
    opts: &MagnetServeOptions<'_>,
) -> Result<ServedMagnet> {
    #[cfg(feature = "embedded-torrent")]
    {
        let play_opts = MagnetPlayOptions {
            player_args: &[],
            audio: false,
            season: opts.season,
            episode: opts.episode,
            file_hint: opts.file_hint,
            sub_lang: None,
            sub_pick: None,
            keep: opts.keep,
            start_secs: None,
            initial_peers: None,
            disable_dht: false,
            vpn_iface: opts.vpn_iface,
            allow_no_vpn: opts.allow_no_vpn,
        };
        start_embedded(magnet, infohash, &play_opts, false, None)
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        let _ = (magnet, infohash, opts);
        Err(Error::EmbeddedTorrentDisabled)
    }
}

/// Subtitle choices for [`serve_magnet_subtitled`] (GUI integrated
/// playback): when `include_subtitles` is set, the serve session
/// resolves and downloads a subtitle exactly like player mode —
/// subject to the same issue-#14 subtitle-name moderation gate —
/// and exposes it via [`EmbeddedSession::subtitle_path`]. CLI
/// `--serve` never sets this (see [`serve_magnet`]).
#[derive(Debug, Clone, Copy)]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI serve path constructs this; CLI builds never call it"
    )
)]
pub(crate) struct ServeSubtitleOptions<'a> {
    /// Resolve and download a subtitle for the served file.
    pub include_subtitles: bool,
    /// Preferred subtitle language (`--sub-lang` equivalent), when given.
    pub sub_lang: Option<&'a str>,
    /// Explicit subtitle choice (`--sub-pick` equivalent): ranked
    /// 1-based position, or `0` for explicitly none; `None` (the GUI
    /// case) uses the safety-gated automatic winner.
    pub sub_pick: Option<usize>,
}

/// Serve-mode counterpart of [`serve_magnet`] for the GUI's
/// integrated player: identical session setup, but when
/// `subs.include_subtitles` holds the chosen subtitle is resolved
/// (explicit pick, then the safety-gated automatic winner — never
/// the TTY picker, which has no GUI surface), moderation-gated by
/// name like player mode, downloaded into the session directory,
/// and exposed on the returned session. Conversion to WebVTT is the
/// caller's job (the GUI service layer); a download failure leaves
/// `subtitle_path` `None` with `subtitle_error` set, and serving
/// continues without subtitles.
///
/// # Errors
///
/// Same failures as [`serve_magnet`], plus
/// [`Error::SubtitlePickOutOfRange`] for an explicit out-of-range pick.
#[allow(
    clippy::missing_const_for_fn,
    reason = "const-eligible only in the no-engine build, where it just returns the disabled error"
)]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI serve path calls this; CLI --serve keeps the subtitle-free serve_magnet"
    )
)]
pub(crate) fn serve_magnet_subtitled(
    magnet: &str,
    infohash: &str,
    opts: &MagnetServeOptions<'_>,
    subs: &ServeSubtitleOptions<'_>,
) -> Result<ServedMagnet> {
    #[cfg(feature = "embedded-torrent")]
    {
        let play_opts = MagnetPlayOptions {
            player_args: &[],
            audio: false,
            season: opts.season,
            episode: opts.episode,
            file_hint: opts.file_hint,
            sub_lang: subs.sub_lang,
            sub_pick: subs.sub_pick,
            keep: opts.keep,
            start_secs: None,
            initial_peers: None,
            disable_dht: false,
            vpn_iface: opts.vpn_iface,
            allow_no_vpn: opts.allow_no_vpn,
        };
        start_embedded(magnet, infohash, &play_opts, subs.include_subtitles, None)
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        let _ = (magnet, infohash, opts, subs);
        Err(Error::EmbeddedTorrentDisabled)
    }
}

/// Playback choices threaded from the CLI into [`play_magnet`].
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent playback switches threaded verbatim from the CLI; grouping them would hide the mapping"
)]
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
    /// Explicit subtitle choice (`--sub-pick`): a 1-based position
    /// into the ranked subtitle candidates, or `0` for no subtitle,
    /// when given.
    pub sub_pick: Option<usize>,
    /// Keep the session directory after playback.
    pub keep: bool,
    /// Resume position in seconds, when continuing a previous viewing.
    pub start_secs: Option<u64>,
    /// Seed peers for the torrent, when given (tests/loopback only).
    ///
    /// Production passes `None`; tests use this to point the fetcher
    /// at a loopback seeder instead of peer discovery.
    pub initial_peers: Option<&'a [SocketAddr]>,
    /// Disable DHT peer discovery (tests/loopback only).
    ///
    /// Production passes `false`; tests set this to guarantee no
    /// external traffic.
    pub disable_dht: bool,
    /// Exact VPN interface name (`--vpn-iface`) for the fail-closed
    /// VPN gate enforced in `start_embedded` (issue #16); `None`
    /// accepts any usual tunnel/desktop-VPN interface.
    pub vpn_iface: Option<&'a str>,
    /// Bypass the fail-closed VPN gate (`--allow-no-vpn`).
    ///
    /// Production passes the CLI flag verbatim (the GUI never sets
    /// it); loopback tests set this explicitly, mirroring
    /// `disable_dht`.
    pub allow_no_vpn: bool,
}

/// Resolve an explicit `--sub-pick` against the ranked subtitle
/// candidates (`ranked` holds indices into the file list, best first):
/// `Some(0)` means no subtitle, `Some(n)` with `1 <= n <= ranked.len()`
/// picks `ranked[n - 1]`; `None` (no explicit pick) returns no
/// subtitle — the automatic winner is the safety-gated
/// [`subtitle::choose_subtitle`], never the raw ranked head.
///
/// # Errors
///
/// Returns [`Error::SubtitlePickOutOfRange`] when `sub_pick` names a
/// position beyond `ranked.len()`.
fn pick_from_ranked(ranked: &[usize], sub_pick: Option<usize>) -> Result<Option<usize>> {
    match sub_pick {
        Some(0) | None => Ok(None),
        Some(n) if n <= ranked.len() => Ok(Some(ranked[n - 1])),
        Some(n) => Err(Error::SubtitlePickOutOfRange {
            pick: u32::try_from(n).unwrap_or(u32::MAX),
            available: u32::try_from(ranked.len()).unwrap_or(u32::MAX),
        }),
    }
}

/// Resolve the subtitle index for GUI serve mode (no TTY picker):
/// an explicit ranked pick wins (including `0` for none and entries
/// in manual-only tiers, which only an explicit choice may pick);
/// otherwise the safety-gated automatic winner
/// ([`subtitle::choose_subtitle`], confirmed tiers only) — never the
/// raw ranked head. This is the selection the integrated player
/// relies on, so the GUI serve path and its tests share it.
///
/// # Errors
///
/// Returns [`Error::SubtitlePickOutOfRange`] when `sub_pick` names a
/// position beyond the ranked candidates.
fn serve_subtitle_index(
    files: &[TorrentFile],
    chosen_video_name: &str,
    sub_lang: Option<&str>,
    sub_pick: Option<usize>,
) -> Result<Option<usize>> {
    match sub_pick {
        Some(_) => {
            let ranked = subtitle::ranked_subtitle_candidates(files, chosen_video_name, sub_lang);
            pick_from_ranked(&ranked, sub_pick)
        }
        None => Ok(subtitle::choose_subtitle(
            files,
            chosen_video_name,
            sub_lang,
        )),
    }
}

/// How the subtitle for a play was chosen, for
/// [`derive_subtitle_pref`]: only explicit user intent is remembered,
/// so the derivation needs to know which path produced the resolved
/// subtitle index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubtitleChoiceSource {
    /// `--sub-pick` was given (including `0` for no subtitle).
    ExplicitPick,
    /// The interactive picker was invoked; its result (explicit
    /// `0`/`n`/`none`, a chosen entry, or the default on
    /// EOF/read-error/exhausted attempts) counts as a picker choice.
    Picker,
    /// `--sub-lang` was given, no `--sub-pick`, and the picker was
    /// not invoked.
    SubLangOnly,
    /// No explicit input: the automatic ranked winner.
    Automatic,
}

/// Normalize a language tag the way `SubtitlePref`'s JSON parsing
/// does (trim + ASCII lowercase), so programmatically constructed
/// `Lang` values match what a history roundtrip would produce.
fn normalized_lang_tag(tag: &str) -> String {
    tag.trim().to_ascii_lowercase()
}

/// Derive the subtitle preference to remember for a play, from the
/// torrent `files`, the resolved `subtitle_index` (an index into
/// `files`, or `None` for no subtitle), how that choice was made
/// (`source`), and the requested `--sub-lang` (`sub_lang`, used only
/// for [`SubtitleChoiceSource::SubLangOnly`]).
///
/// Only explicit intent generalizes, so the automatic ranked winner
/// records nothing:
///
/// - explicit none (`--sub-pick 0`, or the picker returned `None`)
///   → `Some(SubtitlePref::None)`;
/// - explicit pick / picker choice of file `i` → the language tag of
///   `files[i]` as `Some(Lang(normalized tag))`, or no memory when
///   the chosen file is untagged (a tagless name cannot generalize);
/// - `--sub-lang xx` only → `Some(Lang(normalized xx))`, the
///   requested language even if an untagged file won a lower tier;
/// - automatic → `None` (no memory).
fn derive_subtitle_pref(
    files: &[TorrentFile],
    subtitle_index: Option<usize>,
    source: SubtitleChoiceSource,
    sub_lang: Option<&str>,
) -> Option<SubtitlePref> {
    let tag_pref = |index: usize| {
        subtitle::subtitle_lang_tag(&files.get(index)?.name)
            .map(|tag| SubtitlePref::Lang(normalized_lang_tag(&tag)))
    };
    match source {
        SubtitleChoiceSource::ExplicitPick | SubtitleChoiceSource::Picker => {
            subtitle_index.map_or(Some(SubtitlePref::None), tag_pref)
        }
        SubtitleChoiceSource::SubLangOnly => {
            let normalized = normalized_lang_tag(sub_lang.unwrap_or_default());
            if normalized.is_empty() {
                None
            } else if normalized == "none" {
                Some(SubtitlePref::None)
            } else {
                Some(SubtitlePref::Lang(normalized))
            }
        }
        SubtitleChoiceSource::Automatic => None,
    }
}

/// Prompt on stderr for a subtitle choice among `ranked` (indices
/// into `files`, best first), reading lines from stdin. Empty
/// input, EOF, a read failure, or three invalid attempts fall back
/// to `default` — the safety-gated automatic winner
/// ([`subtitle::choose_subtitle`]), or no subtitle when the ranked
/// head is only a manual-only tier; `0`/`n`/`none`
/// (case-insensitive) means no subtitle.
fn prompt_for_subtitle_pick(
    files: &[TorrentFile],
    ranked: &[usize],
    default: Option<usize>,
) -> Option<usize> {
    use std::io::{IsTerminal as _, Write as _};

    if ranked.len() <= 1 || !std::io::stdin().is_terminal() {
        return default;
    }
    // The gated winner, when present, is always the ranked head
    // (position 0); `usize::MAX` marks no default line at all.
    let default_index = if default.is_some() { 0 } else { usize::MAX };
    let enter_hint = if default.is_some() {
        "Enter=1"
    } else {
        "Enter=none"
    };
    let stdin = std::io::stdin();
    let mut lines = stdin.lock();
    for _attempt in 0..3 {
        eprint!(
            "Subtitles:\n{}\nChoice [1-{}, 0=none, {enter_hint}]: ",
            subtitle::format_subtitle_candidates(files, ranked, default_index),
            ranked.len()
        );
        if std::io::stderr().flush().is_err() {
            return default;
        }
        let mut input = String::new();
        match std::io::BufRead::read_line(&mut lines, &mut input) {
            Ok(0) | Err(_) => return default,
            Ok(_) => {}
        }
        if input.trim().is_empty() {
            return default;
        }
        match subtitle::parse_subtitle_pick(&input, ranked.len(), 0) {
            Ok(Some(position)) => return ranked.get(position).copied().or(default),
            Ok(None) => return None,
            Err(message) => eprintln!("{message}"),
        }
    }
    default
}

/// A started embedded session: torrent added, file chosen, range
/// server thread accepting on `url`. Shared by the player path (which
/// hands `url` to the player and then closes) and serve mode (which
/// prints `url`, waits for a signal, then closes). The runtime is
/// multi-threaded and its workers are independent of the caller's
/// thread, so a caller blocking on a signal pipe (or on the player
/// child) never starves the session; connection threads bridge back
/// via the cloned handle exactly as before.
#[cfg(feature = "embedded-torrent")]
pub(crate) struct EmbeddedSession {
    url: String,
    subtitle_path: Option<PathBuf>,
    /// Language tag of the chosen subtitle file, when it carries one
    /// (serve/GUI mode labels the embedded `<track>` with it).
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "read only by the VISTORA GUI serve path (via the accessors below)"
        )
    )]
    subtitle_lang: Option<String>,
    /// Why a resolved subtitle did not land on disk (download
    /// failure/timeout), when one was chosen; `None` when no subtitle
    /// was chosen or it downloaded. Playback continues regardless.
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "read only by the VISTORA GUI serve path (via the accessors below)"
        )
    )]
    subtitle_error: Option<String>,
    /// Remembered explicit subtitle preference for this play,
    /// derived at resolution time (player mode only; `None` in serve
    /// mode, on an automatic choice, or for a tagless explicit pick).
    subtitle_pref: Option<SubtitlePref>,
    dir: PathBuf,
    keep: bool,
    handle: tokio::runtime::Handle,
    session: std::sync::Arc<librqbit::Session>,
    /// The managed torrent, retained for live diagnostics stats
    /// (issue #68): `stats()` is a cheap in-memory snapshot.
    torrent: std::sync::Arc<librqbit::ManagedTorrent>,
    shutdown: std::sync::Arc<std::sync::atomic::AtomicBool>,
    server: Option<std::thread::JoinHandle<()>>,
    /// Owned (never read) so the runtime lives exactly as long as the
    /// session; workers keep running while the caller blocks elsewhere.
    /// Declared last so it drops last, as the local in the original
    /// player flow did (session first, runtime after).
    _runtime: tokio::runtime::Runtime,
}

#[cfg(feature = "embedded-torrent")]
impl EmbeddedSession {
    /// The localhost URL the range server is live on.
    #[must_use]
    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    /// Downloaded subtitle file in the session directory, when one
    /// was resolved and downloaded (serve/GUI mode consumes this;
    /// player mode hands it to the external player).
    #[must_use]
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "player mode reads the field directly; only the VISTORA GUI serve path calls this accessor"
        )
    )]
    pub(crate) fn subtitle_path(&self) -> Option<&std::path::Path> {
        self.subtitle_path.as_deref()
    }

    /// Language tag of the chosen subtitle, when tagged.
    #[must_use]
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "only the VISTORA GUI serve path calls this accessor"
        )
    )]
    pub(crate) fn subtitle_lang(&self) -> Option<&str> {
        self.subtitle_lang.as_deref()
    }

    /// Why a chosen subtitle is unavailable, when it is.
    #[must_use]
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "only the VISTORA GUI serve path calls this accessor"
        )
    )]
    pub(crate) fn subtitle_error(&self) -> Option<&str> {
        self.subtitle_error.as_deref()
    }

    /// Live torrent stats snapshot (issue #68): a cheap lock-and-copy
    /// of librqbit's `TorrentStats`, mapped onto [`LiveTorrentStats`].
    #[must_use]
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "only the VISTORA GUI diagnostics path calls this accessor"
        )
    )]
    #[allow(
        clippy::unnecessary_wraps,
        reason = "Option mirrors the no-engine stub's signature so call sites compile in both builds; a None cell means not-yet-reported"
    )]
    pub(crate) fn live_stats(&self) -> Option<LiveTorrentStats> {
        let stats = self.torrent.stats();
        let live = stats.live.as_ref();
        Some(LiveTorrentStats {
            state: stats.state.to_string(),
            progress_bytes: stats.progress_bytes,
            total_bytes: stats.total_bytes,
            uploaded_bytes: stats.uploaded_bytes,
            finished: stats.finished,
            live_peers: live.map(|live| live.snapshot.peer_stats.live),
            down_mbps: live.map(|live| live.download_speed.mbps),
            up_mbps: live.map(|live| live.upload_speed.mbps),
        })
    }

    /// Stop the range server and session, then purge the session
    /// directory unless kept — identical to the cleanup the player
    /// path ran on player exit.
    pub(crate) fn close(mut self) {
        use std::sync::atomic::Ordering;

        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(server) = self.server.take() {
            let _ = server.join();
        }
        let handle = self.handle.clone();
        let session = &self.session;
        handle.block_on(async move {
            session.stop().await;
        });
        if !self.keep {
            if let Err(error) = std::fs::remove_dir_all(&self.dir) {
                debug!(path = %self.dir.display(), %error, "could not remove torrent session directory");
            }
        }
    }
}

/// Player path: start the session (resolving subtitles), hand the URL
/// to the player, then close. Behaviour is unchanged by the extraction
/// into [`start_embedded`]: same ensure-installed ordering, same
/// subtitle resolution/download, same server, same cleanup.
#[cfg(feature = "embedded-torrent")]
fn play_embedded(
    player: &Player,
    magnet: &str,
    infohash: &str,
    opts: &MagnetPlayOptions<'_>,
) -> Result<EmbeddedOutcome> {
    let started = start_embedded(magnet, infohash, opts, true, Some(player))?;
    // Capture the pref before `close()` consumes the session.
    let subtitle_pref = started.subtitle_pref.clone();
    let ipc_socket = Player::default_ipc_socket_path();
    let result = player.play_from(
        &started.url,
        opts.player_args,
        opts.audio,
        false,
        started.subtitle_path.as_deref(),
        opts.start_secs,
        Some(&ipc_socket),
    );
    started.close();
    result.map(|position_secs| EmbeddedOutcome {
        position_secs,
        subtitle_pref,
    })
}

/// Pre-player setup shared by player and serve modes: pass the
/// self-enforced VPN gate (issue #16), optionally ensure the player
/// is installed (skipped in serve mode, where no player launches),
/// build the runtime/session, add the torrent, wait
/// for metadata, choose the file, (player mode only) resolve and
/// download the subtitle, then bind the range-server listener and
/// spawn its accept thread. Returns with the server live; the caller
/// owns what happens next and must eventually call
/// [`EmbeddedSession::close`].
#[cfg(feature = "embedded-torrent")]
#[expect(
    clippy::too_many_lines,
    reason = "one linear setup flow: session setup, metadata wait, file/subtitle choice, range server"
)]
#[allow(
    clippy::too_many_arguments,
    reason = "playback choices threaded from the CLI alongside the shared setup switches"
)]
fn start_embedded(
    magnet: &str,
    infohash: &str,
    opts: &MagnetPlayOptions<'_>,
    include_subtitles: bool,
    player: Option<&Player>,
) -> Result<EmbeddedSession> {
    use std::io::IsTerminal as _;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let MagnetPlayOptions {
        season,
        episode,
        file_hint,
        sub_lang,
        sub_pick,
        keep,
        initial_peers,
        disable_dht,
        vpn_iface,
        allow_no_vpn,
        ..
    } = *opts;

    // Self-enforced fail-closed VPN gate (issue #16): every play/serve
    // path funnels through here (`play_magnet` via `play_embedded`,
    // `serve_magnet` directly), so no caller can add a torrent with
    // the VPN down by forgetting its own pre-check. Production
    // callers already checked; this re-check is a cheap interface
    // read (name + up-state) and is load-bearing for future callers.
    ensure_vpn(vpn_iface, allow_no_vpn)?;

    if let Some(player) = player {
        player.ensure_installed()?;
    }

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
    restrict_dir_perms(&dir);

    let magnet = magnet.to_string();
    // The torrent's overall name (`dn=`) for the moderation gate,
    // extracted before the magnet string moves into the setup future.
    let torrent_name = parse_magnet(&magnet).ok().and_then(|parsed| parsed.name);
    let setup_dir = dir.clone();
    // The interactive TTY picker exists only for the external-player
    // path; GUI serve (`player` is `None` with subtitles included)
    // must never block on a terminal prompt nobody can answer.
    let allow_picker = player.is_some();
    let (session, torrent, chosen, subtitle_path, subtitle_pref, subtitle_lang, subtitle_error) =
        handle.block_on(async move {
        // Residual (issue #12): pinned librqbit 8.1.1 cannot bind
        // peer traffic to a named interface or local IP — its
        // `SessionOptions` has no interface/bind/listen-IP field
        // (only timeouts via `peer_opts`, `listen_port_range`, and a
        // SOCKS proxy), its listener binds 0.0.0.0 when a port range
        // is set (unset here), and outgoing peers use an unbound
        // `TcpStream::connect`. So no binding is faked here: the
        // startup up-check in `ensure_vpn` is the whole gate, with
        // no mid-stream re-check. Closing this needs upstream
        // binding support or a pin change.
        let session = librqbit::Session::new_with_opts(
            setup_dir.clone(),
            librqbit::SessionOptions {
                persistence: None,
                disable_dht_persistence: true,
                disable_dht,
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
                    initial_peers: initial_peers.map(<[SocketAddr]>::to_vec),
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
        let (files, internal_name): (Vec<TorrentFile>, Option<String>) = torrent
            .with_metadata(|meta| {
                (
                    meta.file_infos
                        .iter()
                        .enumerate()
                        .map(|(id, info)| TorrentFile {
                            id,
                            name: info.relative_filename.to_string_lossy().into_owned(),
                            len: info.len,
                        })
                        .collect(),
                    // The torrent root name from the metadata `info`
                    // dict (`TorrentMetadata::name`, librqbit 8.1.1
                    // `torrent_state/mod.rs`): the internal name the
                    // `dn=`-only gate never saw (issue #14). Preferring
                    // this over `ManagedTorrent::name()` keeps it
                    // distinct from the magnet `dn=` fallback.
                    meta.name.clone(),
                )
            })
            .map_err(|e| Error::TorrentFailed {
                detail: format!("could not list torrent files: {e:#}"),
            })?;
        // Trackers as the post-init handle exposes them
        // (`ManagedTorrentShared::trackers`, via `shared()`).
        // Residual (issue #14): for a magnet-resolved torrent this
        // set is exactly the magnet's `tr=` trackers — librqbit
        // builds it from `magnet.trackers` and synthesises the
        // `.torrent` bytes from the info dict plus those trackers.
        // The original torrent file's `announce`/`announce-list`
        // live *outside* the info dict, which is all a BEP9
        // metadata exchange transfers, and `TorrentMetaV1Info`
        // carries no tracker fields, so no other tracker list is
        // exposed after `wait_until_initialized`; checking this set
        // is the sound available scope.
        let mut trackers: Vec<String> = torrent
            .shared()
            .trackers
            .iter()
            .map(std::string::ToString::to_string)
            .collect();
        trackers.sort();
        let index = choose_file(&files, season, episode, file_hint).map_err(|error| match error {
            FileChoiceError::HintNotFound => Error::TorrentFileNotFound {
                // Invariant: HintNotFound is only returned for Some(hint).
                hint: file_hint.unwrap_or_default().to_string(),
            },
            FileChoiceError::NoPlayableFile => Error::TorrentNoPlayableFile,
        })?;
        debug!(file = %files[index].name, bytes = files[index].len, "torrent file chosen");
        // Strict playback gate: the chosen file (and the torrent's
        // overall `dn=` name, its internal metadata root name, and
        // its trackers — issue #14) must pass the adult-content
        // filter before anything is served or handed to a player.
        // This is the last line of defense for magnet playback —
        // the caller treats the error as a failed copy and tries
        // the next hit. (Residual: this gate can only run here,
        // after the metadata fetch behind the startup VPN gate —
        // the post-contact nature is inherent to checking
        // metadata-derived inputs.)
        if chosen_file_blocked(
            &files[index].name,
            torrent_name.as_deref(),
            internal_name.as_deref(),
            &trackers,
            None,
        ) {
            return Err(Error::ModerationBlocked {
                detail: files[index].name.clone(),
            });
        }
        // Subtitles: resolved when the caller asks for them —
        // player mode always, GUI serve mode via
        // `serve_magnet_subtitled`, CLI serve mode never (no player
        // consumes a subtitle file there). Explicit --sub-pick wins,
        // then (external-player path only) the interactive TTY
        // picker, then the safety-gated automatic winner. Unlike the
        // download below this resolution is not best-effort: an
        // out-of-range --sub-pick is a usage error.
        let (subtitle, subtitle_pref, subtitle_lang) = if include_subtitles {
            let ranked =
                subtitle::ranked_subtitle_candidates(&files, &files[index].name, sub_lang);
            let (subtitle_index, source) = match sub_pick {
                Some(_) => (pick_from_ranked(&ranked, sub_pick)?, SubtitleChoiceSource::ExplicitPick),
                None if allow_picker && ranked.len() > 1 && std::io::stdin().is_terminal() => (
                    prompt_for_subtitle_pick(
                        &files,
                        &ranked,
                        subtitle::choose_subtitle(&files, &files[index].name, sub_lang),
                    ),
                    SubtitleChoiceSource::Picker,
                ),
                None => (
                    // Safety-gated automatic winner (also the GUI
                    // serve resolution: `serve_subtitle_index` with
                    // no pick): never the raw ranked head
                    // (manual-only tiers must not be silently
                    // attached).
                    serve_subtitle_index(&files, &files[index].name, sub_lang, sub_pick)?,
                    if sub_lang.is_some() {
                        SubtitleChoiceSource::SubLangOnly
                    } else {
                        SubtitleChoiceSource::Automatic
                    },
                ),
            };
            let subtitle_pref = derive_subtitle_pref(&files, subtitle_index, source, sub_lang);
            let subtitle_lang = subtitle_index
                .and_then(|sub_index| subtitle::subtitle_lang_tag(&files[sub_index].name));
            (
                subtitle_index.map(|sub_index| files[sub_index].clone()),
                subtitle_pref,
                subtitle_lang,
            )
        } else {
            (None, None, None)
        };
        // Subtitle gate (issue #14): the chosen subtitle is only
        // known after the resolution above (explicit pick / picker /
        // automatic winner), so it is checked here — the same gate
        // and error shape as the video file — before any download.
        // An explicit pick/picker choice of an adult-named subtitle
        // refuses playback rather than being handed to the player.
        if let Some(subtitle_file) = &subtitle {
            if chosen_file_blocked(
                &files[index].name,
                torrent_name.as_deref(),
                internal_name.as_deref(),
                &trackers,
                Some(&subtitle_file.name),
            ) {
                return Err(Error::ModerationBlocked {
                    detail: subtitle_file.name.clone(),
                });
            }
        }
        let chosen = files
            .into_iter()
            .nth(index)
            .ok_or_else(|| Error::TorrentFailed {
                detail: "chosen torrent file vanished from the file list".to_string(),
            })?;
        let (subtitle_path, subtitle_error) = match subtitle {
            Some(subtitle) => {
                debug!(file = %subtitle.name, bytes = subtitle.len, "torrent subtitle chosen");
                // Bounded: a piece-starved subtitle must not delay playback
                // forever; on timeout we simply play without it.
                match tokio::time::timeout(
                    Duration::from_secs(SUBTITLE_TIMEOUT_SECS),
                    download_subtitle(torrent.clone(), &subtitle, &setup_dir),
                )
                .await
                {
                    Ok(Some(path)) => (Some(path), None),
                    Ok(None) => (
                        None,
                        Some(format!(
                            "subtitle {} could not be downloaded; playing without it",
                            subtitle.name
                        )),
                    ),
                    Err(_) => {
                        debug!(file = %subtitle.name, secs = SUBTITLE_TIMEOUT_SECS, "subtitle download timed out; playing without it");
                        (
                            None,
                            Some(format!(
                                "subtitle {} timed out after {SUBTITLE_TIMEOUT_SECS}s; playing without it",
                                subtitle.name
                            )),
                        )
                    }
                }
            }
            None => (None, None),
        };
        Ok((
            session,
            torrent,
            chosen,
            subtitle_path,
            subtitle_pref,
            subtitle_lang,
            subtitle_error,
        ))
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

    Ok(EmbeddedSession {
        url,
        subtitle_path,
        subtitle_lang,
        subtitle_error,
        subtitle_pref,
        dir,
        keep,
        _runtime: runtime,
        handle,
        session,
        torrent,
        shutdown,
        server: Some(server),
    })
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
    let path = dir.join(format!(
        "subtitle.{}",
        subtitle::subtitle_extension(&subtitle.name)
    ));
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
    fn session_dir_is_unique_per_call_and_keeps_infohash_prefix() {
        let infohash = "a779fa758f2229586eebc2e5960eb32fe5659596";
        let first = session_dir(infohash);
        let second = session_dir(infohash);
        assert_ne!(first, second);
        for dir in [&first, &second] {
            assert_eq!(
                dir.parent().and_then(|p| p.file_name()),
                Some(std::ffi::OsStr::new("playr-torrent"))
            );
            let leaf = dir
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            assert!(
                leaf.starts_with(&format!("{infohash}-{}-", std::process::id())),
                "{leaf}"
            );
        }
        assert_eq!(
            session_leaf_name(infohash, 7, 42, 3),
            format!("{infohash}-7-42-3")
        );
    }

    #[test]
    fn chosen_file_gate_allows_clean_names() {
        assert!(!chosen_file_blocked(
            "Sintel.2010.1080p.mkv",
            None,
            None,
            &[],
            None
        ));
        assert!(!chosen_file_blocked(
            "Sintel.2010.1080p.mkv",
            Some("Sintel 2010"),
            Some("Sintel 2010"),
            &["https://tracker.example.org/announce".to_string()],
            Some("Sintel.2010.srt"),
        ));
        // Blocked chosen-file name, and a blocked torrent overall
        // name behind a clean file name, both refuse. (Assumes the
        // test process has no PLAYR_MODERATION_ADMIN=1 override.)
        assert!(chosen_file_blocked(
            "Hot.Porn.Stars.XXX.2023.mkv",
            None,
            None,
            &[],
            None
        ));
        assert!(chosen_file_blocked(
            "movie.mkv",
            Some("Hot.Porn.Stars.XXX.2023"),
            None,
            &[],
            None
        ));
    }

    #[test]
    fn chosen_file_gate_blocks_on_adult_internal_name_behind_clean_file() {
        // Issue #14: a cleanly named file inside an adult torrent
        // whose root/internal name (from metadata, not `dn=`) is
        // adult must refuse even with no `dn=` at all.
        assert!(chosen_file_blocked(
            "video.mkv",
            None,
            Some("Hot.Porn.Stars.XXX.2023"),
            &[],
            None,
        ));
        assert!(chosen_file_blocked(
            "video.mkv",
            Some("A Clean Name"),
            Some("Hot.Porn.Stars.XXX.2023"),
            &[],
            None,
        ));
    }

    #[test]
    fn chosen_file_gate_blocks_on_denylisted_tracker_host() {
        // Issue #14: a denylisted tracker host (built-in source
        // token) blocks even when every name is clean.
        assert!(chosen_file_blocked(
            "Sintel.2010.1080p.mkv",
            Some("Sintel 2010"),
            Some("Sintel 2010"),
            &[
                "https://tracker.example.org/announce".to_string(),
                "https://pornhub.example/announce".to_string(),
            ],
            None,
        ));
        // A clean tracker list does not block.
        assert!(!chosen_file_blocked(
            "Sintel.2010.1080p.mkv",
            Some("Sintel 2010"),
            Some("Sintel 2010"),
            &["https://tracker.example.org/announce".to_string()],
            None,
        ));
    }

    #[test]
    fn chosen_file_gate_blocks_on_adult_subtitle_name() {
        assert!(chosen_file_blocked(
            "Sintel.2010.1080p.mkv",
            Some("Sintel 2010"),
            Some("Sintel 2010"),
            &[],
            Some("Hot.Porn.Stars.XXX.2023.srt"),
        ));
    }

    #[test]
    fn chosen_file_gate_admin_override_lifts_all_new_inputs() {
        // The override is exercised through the explicit-flag inner
        // gate (the `is_visible_with_override` pattern) so no test
        // mutates `PLAYR_MODERATION_ADMIN` in the process env.
        let trackers = vec!["https://pornhub.example/announce".to_string()];
        assert!(!chosen_file_blocked_with_override(
            "video.mkv",
            None,
            Some("Hot.Porn.Stars.XXX.2023"),
            &trackers,
            Some("Hot.Porn.Stars.XXX.2023.srt"),
            true,
        ));
        assert!(chosen_file_blocked_with_override(
            "video.mkv",
            None,
            Some("Hot.Porn.Stars.XXX.2023"),
            &trackers,
            Some("Hot.Porn.Stars.XXX.2023.srt"),
            false,
        ));
    }

    #[test]
    fn vpn_present_honours_a_configured_name_over_the_defaults() {
        assert!(vpn_present(&names(&["myvpn"]), Some("myvpn")));
        assert!(!vpn_present(&names(&["tun0"]), Some("myvpn")));
        assert!(!vpn_present(&names(&[]), Some("wg0")));
        // Case/spelling-insensitive: a user-typed "surfshark" must match
        // the SurfsharkWireGuard adapter Windows creates.
        assert!(vpn_present(
            &names(&["SurfsharkWireGuard"]),
            Some("surfshark")
        ));
        assert!(vpn_present(
            &names(&["SurfsharkWireGuard"]),
            Some("SURFSHARK")
        ));
        assert!(vpn_present(
            &names(&["SurfsharkWireGuard"]),
            Some("SurfsharkWireGuard")
        ));
        assert!(!vpn_present(
            &names(&["SurfsharkWireGuard"]),
            Some("nordvpn")
        ));
        assert!(!vpn_present(&names(&["Ethernet"]), Some("surfshark")));
    }

    #[test]
    fn vpn_present_pinned_match_is_exact_or_a_long_prefix_or_suffix() {
        // Tightened pinned matching (#15): a short pin must not be
        // satisfied by prefix containment, a longer pin must not be
        // satisfied by reverse containment (the iface being inside
        // the pin), and a pin occurring only mid-name must not match.
        for (iface, wanted) in [
            ("wg0", "wg"),
            ("wg1", "wg"),
            ("wg0", "wg0garbage"),
            ("tun0", "tun0garbage"),
            ("Surfshark", "surfsharkwireguard"),
            ("SurfsharkWireGuard", "shark"),
            ("tun0", ""),
            ("tun0", "   "),
            ("wg0", "---"),
        ] {
            assert!(
                !vpn_present(&names(&[iface]), Some(wanted)),
                "pin {wanted:?} must not match {iface:?}"
            );
        }
        // Exact compact equality always matches, whatever the length,
        // and is spelling/case/space-insensitive.
        for (iface, wanted) in [
            ("wg0", "wg0"),
            ("wg0", "WG0"),
            ("wg", "wg"),
            ("tun0", "tun0"),
            ("NordLynx", "nordlynx"),
            ("NordLynx", "NORDLYNX"),
            ("NordLynx", "Nord Lynx"),
            ("NordLynx", " nordlynx "),
            ("WireGuard Tunnel", "wireguardtunnel"),
            ("myvpn", "myvpn"),
        ] {
            assert!(
                vpn_present(&names(&[iface]), Some(wanted)),
                "pin {wanted:?} must match {iface:?}"
            );
        }
        // Prefix/suffix containment still matches for pins of
        // length >= 3, so vendor adapter names keep working.
        for (iface, wanted) in [
            ("NordLynx Tunnel", "nordlynx"),
            ("SurfsharkWireGuard", "surfshark"),
            ("SurfsharkWireGuard", "wireguard"),
            ("OpenVPN Data Channel Offload for Surfshark", "surfshark"),
        ] {
            assert!(
                vpn_present(&names(&[iface]), Some(wanted)),
                "pin {wanted:?} must match {iface:?}"
            );
        }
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
    fn vpn_present_recognises_known_desktop_vpn_adapter_names() {
        for iface in [
            "OpenVPN Data Channel Offload for Surfshark",
            "Surfshark",
            "NordLynx",
            "NordVPN",
            "Mullvad",
            "ProtonVPN",
            "Proton VPN",
            "ExpressVPN Tunnel",
            "WireGuard Tunnel",
        ] {
            assert!(vpn_present(&names(&[iface]), None), "{iface}");
        }
        // Generic/tunnel-sounding non-VPN adapters do not count.
        for iface in [
            "Ethernet",
            "Wi-Fi",
            "Teredo Tunneling Pseudo-Interface",
            "VMware Network Adapter VMnet8",
            "vEthernet (Default Switch)",
        ] {
            assert!(!vpn_present(&names(&[iface]), None), "{iface}");
        }
    }

    #[test]
    fn parse_adapter_names_trims_skips_blanks_and_dedups_preserving_order() {
        let output = "  Ethernet\r\n\nWi-Fi\nEthernet\n  tun0  \nWi-Fi\n";
        assert_eq!(
            parse_adapter_names(output),
            names(&["Ethernet", "Wi-Fi", "tun0"])
        );
    }

    #[test]
    fn parse_adapter_names_returns_empty_for_empty_or_blank_output() {
        assert_eq!(parse_adapter_names(""), names(&[]));
        assert_eq!(parse_adapter_names("\r\n  \n\t\n"), names(&[]));
    }

    #[test]
    fn parse_adapter_names_keeps_only_up_adapters_when_status_present() {
        let output = "NordLynx|Up\nEthernet|Disconnected\nWi-Fi|Up\nMullvad|Down\n";
        assert_eq!(parse_adapter_names(output), names(&["NordLynx", "Wi-Fi"]));
    }

    #[test]
    fn parse_adapter_names_keeps_names_with_spaces_intact() {
        // Windows adapter names commonly contain spaces.
        let output = "Local Area Connection\nTailscale\n";
        assert_eq!(
            parse_adapter_names(output),
            names(&["Local Area Connection", "Tailscale"])
        );
    }

    #[test]
    fn parse_flags_up_reads_the_iff_up_bit_from_sysfs_flags() {
        for (flags, expected) in [
            ("0x1003\n", Some(true)),
            ("0x1002\n", Some(false)),
            ("0x1", Some(true)),
            ("0x0", Some(false)),
            (" 0X91 \n", Some(true)),
            ("0x90", Some(false)),
            ("", None),
            ("  \n", None),
            ("garbage", None),
            ("0x", None),
            ("-1", None),
            ("0x1_0000_0000_0000_0000", None),
        ] {
            assert_eq!(parse_flags_up(flags), expected, "{flags:?}");
        }
    }

    #[test]
    fn iface_up_from_prefers_operstate_up_down_and_falls_back_to_flags() {
        for ((flags, operstate), expected) in [
            ((Some("0x91"), Some("up")), true),
            ((Some("0x90"), Some("up")), true),
            ((Some("0x91"), Some("down")), false),
            ((Some("0x91"), Some("unknown")), true),
            ((Some("0x90"), Some("unknown")), false),
            ((Some("0x91"), None), true),
            ((Some("0x90"), None), false),
            ((None, Some("up")), true),
            ((None, Some("down")), false),
            ((None, Some("unknown")), false),
            ((None, None), false),
            ((Some("garbage"), None), false),
            ((Some("0x90"), Some("  UP\n")), true),
            ((Some("0x91"), Some("Down")), false),
            ((Some("garbage"), Some("unknown")), false),
        ] {
            assert_eq!(
                iface_up_from(flags, operstate),
                expected,
                "flags={flags:?} operstate={operstate:?}"
            );
        }
    }

    fn write_fake_iface(
        root: &std::path::Path,
        name: &str,
        flags: Option<&str>,
        operstate: Option<&str>,
    ) {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).expect("fake iface dir");
        if let Some(flags) = flags {
            std::fs::write(dir.join("flags"), flags).expect("write flags");
        }
        if let Some(operstate) = operstate {
            std::fs::write(dir.join("operstate"), operstate).expect("write operstate");
        }
    }

    #[test]
    fn vpn_present_linux_at_requires_an_up_matching_interface() {
        let root = tempfile::tempdir().expect("tempdir");
        // A present-but-down tun0 must not satisfy the gate (issue #12):
        // traffic would egress via eth0 instead.
        write_fake_iface(root.path(), "tun0", Some("0x90\n"), Some("down\n"));
        write_fake_iface(root.path(), "eth0", Some("0x1003\n"), Some("up\n"));
        assert!(!vpn_present_linux_at(root.path(), None));
        assert!(!vpn_present_linux_at(root.path(), Some("tun0")));
        let mut listed = list_up_interfaces_at(root.path());
        listed.sort();
        assert_eq!(listed, names(&["eth0"]));
    }

    #[test]
    fn vpn_present_linux_at_falls_back_to_flags_and_fails_closed_on_unreadable_sysfs() {
        let root = tempfile::tempdir().expect("tempdir");
        // operstate `unknown` (common for tunnels) falls back to flags.
        write_fake_iface(root.path(), "tun0", Some("0x91\n"), Some("unknown\n"));
        assert!(vpn_present_linux_at(root.path(), None));
        assert!(vpn_present_linux_at(root.path(), Some("tun0")));

        let unreadable = tempfile::tempdir().expect("tempdir");
        write_fake_iface(unreadable.path(), "tun0", None, None);
        assert!(!vpn_present_linux_at(unreadable.path(), None));
        assert!(!vpn_present_linux_at(unreadable.path(), Some("tun0")));

        let missing = unreadable.path().join("no-such-dir");
        assert!(!vpn_present_linux_at(&missing, None));
    }

    #[test]
    fn vpn_present_linux_at_any_up_match_passes_but_pinned_down_does_not() {
        let root = tempfile::tempdir().expect("tempdir");
        write_fake_iface(root.path(), "tun0", Some("0x90\n"), Some("down\n"));
        // No operstate file: flags alone decide.
        write_fake_iface(root.path(), "wg0", Some("0x1003\n"), None);
        assert!(vpn_present_linux_at(root.path(), None));
        assert!(!vpn_present_linux_at(root.path(), Some("tun0")));
        assert!(vpn_present_linux_at(root.path(), Some("wg0")));
        // The tightened pinned rule (#15) is not loosened by the up check.
        assert!(!vpn_present_linux_at(root.path(), Some("wg")));
    }

    #[test]
    fn engine_vpn_gate_fails_closed_when_no_vpn_is_present() {
        // `start_embedded` runs this gate before creating its session
        // or adding any torrent (issue #16), so a down/unpinned tunnel
        // must trip `TorrentVpnDown` here, at the gate helper.
        let root = tempfile::tempdir().expect("tempdir");
        write_fake_iface(root.path(), "tun0", Some("0x90\n"), Some("down\n"));
        write_fake_iface(root.path(), "eth0", Some("0x1003\n"), Some("up\n"));
        let err = ensure_vpn_linux_at(root.path(), None, false)
            .expect_err("no up VPN iface must fail the gate");
        assert!(
            matches!(err, Error::TorrentVpnDown { .. }),
            "expected TorrentVpnDown, got {err:?}"
        );
        let err = ensure_vpn_linux_at(root.path(), Some("tun0"), false)
            .expect_err("a pinned down iface must fail the gate");
        assert!(
            matches!(err, Error::TorrentVpnDown { ref wanted } if wanted == "tun0"),
            "expected TorrentVpnDown for tun0, got {err:?}"
        );
    }

    #[test]
    fn engine_vpn_gate_bypasses_only_with_explicit_allow_no_vpn() {
        let root = tempfile::tempdir().expect("tempdir");
        write_fake_iface(root.path(), "tun0", Some("0x90\n"), Some("down\n"));
        // Same down/absent tunnel, explicit opt-in: the loopback test
        // fixtures rely on this bypass (issue #16).
        ensure_vpn_linux_at(root.path(), None, true).expect("allow_no_vpn bypasses the gate");
        ensure_vpn_linux_at(root.path(), Some("tun0"), true)
            .expect("allow_no_vpn bypasses even a pinned iface");
        // And an up pinned iface passes without the bypass.
        write_fake_iface(root.path(), "wg0", Some("0x1003\n"), Some("up\n"));
        ensure_vpn_linux_at(root.path(), Some("wg0"), false)
            .expect("an up pinned iface passes the gate");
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
    fn choose_file_skips_largest_preview_when_a_real_feature_exists() {
        // The classic movie-torrent shape: a big sample and a trailer
        // must not beat the (smaller) feature, and non-video game
        // payloads are ignored outright.
        let files = vec![
            file(0, "Game.iso", 9_000_000),
            file(1, "Movie.2024.1080p.mkv", 1_000),
            file(2, "Movie.2024.sample.mkv", 5_000),
            file(3, "Movie.2024.Trailer.mkv", 4_000),
            file(4, "setup.exe", 8_000_000),
        ];
        assert_eq!(choose_file(&files, None, None, None), Ok(1));
        // Even when the requested episode has no match, the real-feature
        // tier (not the largest overall) is the fallback.
        assert_eq!(choose_file(&files, Some(1), Some(2), None), Ok(1));
    }

    #[test]
    fn choose_file_non_video_payloads_alone_are_no_playable_file() {
        let files = vec![
            file(0, "Game.iso", 9_000_000),
            file(1, "setup.exe", 8_000_000),
            file(2, "crack/keygen.exe", 10),
            file(3, "readme.nfo", 10),
        ];
        assert_eq!(
            choose_file(&files, None, None, None),
            Err(FileChoiceError::NoPlayableFile)
        );
    }

    #[test]
    fn choose_file_falls_back_to_largest_preview_when_only_previews_exist() {
        // Coordinator decision: a preview-only torrent still yields its
        // largest preview (playable) rather than NoPlayableFile.
        let files = vec![
            file(0, "Movie.sample.mkv", 300),
            file(1, "Movie.trailer.mkv", 900),
            file(2, "Movie.teaser.mkv", 100),
        ];
        assert_eq!(choose_file(&files, None, None, None), Ok(1));
    }

    #[test]
    fn choose_file_hint_still_selects_a_preview_explicitly() {
        // The hint tier is unchanged: an explicit hint for the trailer
        // picks the trailer even though a real feature exists.
        let files = vec![
            file(0, "Movie.2024.mkv", 5_000),
            file(1, "Movie.Trailer.mkv", 900),
        ];
        assert_eq!(choose_file(&files, None, None, Some("trailer")), Ok(1));
        // And a hint matching nothing still fails closed (no fall-through
        // to the real-feature tier).
        assert_eq!(
            choose_file(&files, None, None, Some("absent")),
            Err(FileChoiceError::HintNotFound)
        );
    }

    #[test]
    fn is_preview_name_detects_markers_without_nuking_title_start_markers() {
        assert!(is_preview_name("Movie.2024.sample.mkv"));
        assert!(is_preview_name("Movie Trailer.mp4"));
        assert!(is_preview_name("Movie.teaser.mkv"));
        assert!(is_preview_name("Extras/Bonus Feature.mkv"));
        assert!(is_preview_name("proof.mkv"));
        assert!(is_preview_name("Sample.mkv"));
        assert!(is_preview_name("Trailer.2024.1080p.mkv"));
        // "Trailer" as the first title word of a series name is a title,
        // not a preview marker.
        assert!(!is_preview_name("Trailer Park Boys S01E01.mkv"));
        assert!(!is_preview_name("Trailer Park Boys.mkv"));
        assert!(!is_preview_name("Movie.2024.1080p.mkv"));
        // Whole tokens only: these merely *contain* a marker substring.
        assert!(!is_preview_name("The Sampler mit.mkv"));
    }

    #[test]
    fn pick_from_ranked_without_a_pick_returns_no_subtitle() {
        // No explicit pick must never fall back to the ranked head:
        // the automatic winner is the safety-gated choose_subtitle.
        assert_eq!(
            pick_from_ranked(&[5, 2, 9], None).expect("no pick is not an error"),
            None
        );
        assert_eq!(
            pick_from_ranked(&[], None).expect("no pick is not an error"),
            None
        );
        assert_eq!(
            pick_from_ranked(&[7], None).expect("no pick is not an error"),
            None
        );
    }

    #[test]
    fn pick_from_ranked_some_zero_returns_no_subtitle_even_with_candidates() {
        assert_eq!(
            pick_from_ranked(&[5, 2, 9], Some(0)).expect("pick 0 is not an error"),
            None
        );
        assert_eq!(
            pick_from_ranked(&[], Some(0)).expect("pick 0 is not an error"),
            None
        );
    }

    #[test]
    fn pick_from_ranked_some_within_range_returns_the_ranked_entry_at_that_position() {
        assert_eq!(
            pick_from_ranked(&[5, 2, 9], Some(1)).expect("in-range pick is not an error"),
            Some(5)
        );
        assert_eq!(
            pick_from_ranked(&[5, 2, 9], Some(2)).expect("in-range pick is not an error"),
            Some(2)
        );
        assert_eq!(
            pick_from_ranked(&[5, 2, 9], Some(3)).expect("in-range pick is not an error"),
            Some(9)
        );
    }

    #[test]
    fn serve_subtitle_index_auto_picks_confirmed_tiers_only() {
        // Confirmed stem match: auto-picked without a pick.
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.en.srt", 100),
            file(2, "Other.srt", 5000),
        ];
        assert_eq!(
            serve_subtitle_index(&files, "Movie.mkv", None, None).expect("no pick"),
            Some(1)
        );
        // Only manual-only tiers (unrelated largest, or wrong-language
        // stem match with a language requested): no auto-pick, never
        // the raw ranked head.
        let unrelated = vec![
            file(0, "Movie.mkv", 900),
            file(1, "a.srt", 100),
            file(2, "b.ass", 300),
        ];
        assert_eq!(
            serve_subtitle_index(&unrelated, "Movie.mkv", None, None).expect("no pick"),
            None
        );
        let wrong_lang = vec![file(0, "Movie.fr.srt", 100), file(1, "Other.srt", 5000)];
        assert_eq!(
            serve_subtitle_index(&wrong_lang, "Movie.mkv", Some("en"), None).expect("no pick"),
            None
        );
        // Requested-language confirmed tier picks.
        let wanted = vec![file(0, "Movie.fr.srt", 5000), file(1, "Movie.en.srt", 10)];
        assert_eq!(
            serve_subtitle_index(&wanted, "Movie.mkv", Some("en"), None).expect("no pick"),
            Some(1)
        );
    }

    #[test]
    fn serve_subtitle_index_explicit_pick_may_choose_manual_tiers_and_zero_means_none() {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.fr.srt", 100),
            file(2, "Other.srt", 5000),
        ];
        // Ranked (en requested): stem match (manual-only tier) first,
        // then largest overall. An explicit pick may take either.
        assert_eq!(
            serve_subtitle_index(&files, "Movie.mkv", Some("en"), Some(1)).expect("pick 1"),
            Some(1)
        );
        assert_eq!(
            serve_subtitle_index(&files, "Movie.mkv", Some("en"), Some(2)).expect("pick 2"),
            Some(2)
        );
        assert_eq!(
            serve_subtitle_index(&files, "Movie.mkv", Some("en"), Some(0)).expect("pick 0"),
            None
        );
        let error =
            serve_subtitle_index(&files, "Movie.mkv", Some("en"), Some(9)).expect_err("pick 9");
        assert!(matches!(
            error,
            Error::SubtitlePickOutOfRange {
                pick: 9,
                available: 2
            }
        ));
    }

    #[test]
    fn pick_from_ranked_some_beyond_the_candidates_is_a_usage_error() {
        let error = pick_from_ranked(&[5, 2], Some(9))
            .expect_err("a pick beyond the candidates must be an error");
        assert_eq!(error.to_string(), "--sub-pick 9: only 2 subtitle(s) found");
        assert!(error.is_usage());
        assert!(matches!(
            error,
            Error::SubtitlePickOutOfRange {
                pick: 9,
                available: 2
            }
        ));
        let error =
            pick_from_ranked(&[], Some(1)).expect_err("a pick with no candidates must be an error");
        assert!(matches!(
            error,
            Error::SubtitlePickOutOfRange {
                pick: 1,
                available: 0
            }
        ));
    }

    #[test]
    fn derive_subtitle_pref_records_explicit_none_for_zero_pick_and_picker_none() {
        let files = vec![file(0, "Movie.mkv", 900), file(1, "Movie.en.srt", 100)];
        assert_eq!(
            derive_subtitle_pref(&files, None, SubtitleChoiceSource::ExplicitPick, None),
            Some(SubtitlePref::None)
        );
        assert_eq!(
            derive_subtitle_pref(&files, None, SubtitleChoiceSource::Picker, None),
            Some(SubtitlePref::None)
        );
    }

    #[test]
    fn derive_subtitle_pref_tags_an_explicit_or_picker_choice_and_normalizes_it() {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.FR.srt", 100),
            file(2, "Movie.pt-BR.srt", 100),
        ];
        assert_eq!(
            derive_subtitle_pref(&files, Some(1), SubtitleChoiceSource::ExplicitPick, None),
            Some(SubtitlePref::Lang("fr".to_string()))
        );
        // Picker choice (including an EOF/empty-input default, which
        // the caller reports as a picker choice of the default index)
        // follows the same tag rule; the canonical `pt-BR` tag is
        // normalized to the history JSON spelling `pt-br`.
        assert_eq!(
            derive_subtitle_pref(&files, Some(2), SubtitleChoiceSource::Picker, None),
            Some(SubtitlePref::Lang("pt-br".to_string()))
        );
        assert_eq!(
            derive_subtitle_pref(&files, Some(1), SubtitleChoiceSource::Picker, Some("en")),
            Some(SubtitlePref::Lang("fr".to_string())),
            "a picker choice wins over the requested language"
        );
    }

    #[test]
    fn derive_subtitle_pref_records_no_memory_for_a_tagless_explicit_choice() {
        let files = vec![file(0, "Movie.mkv", 900), file(1, "Movie.srt", 100)];
        assert_eq!(
            derive_subtitle_pref(&files, Some(1), SubtitleChoiceSource::ExplicitPick, None),
            None
        );
        assert_eq!(
            derive_subtitle_pref(&files, Some(1), SubtitleChoiceSource::Picker, None),
            None
        );
    }

    #[test]
    fn derive_subtitle_pref_records_the_requested_lang_for_sub_lang_only() {
        // The untagged exact-stem file wins a lower tier for
        // `--sub-lang fr`, but the requested language is recorded.
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.srt", 100),
            file(2, "Movie.fr.srt", 200),
        ];
        assert_eq!(
            derive_subtitle_pref(
                &files,
                Some(1),
                SubtitleChoiceSource::SubLangOnly,
                Some(" FR ")
            ),
            Some(SubtitlePref::Lang("fr".to_string()))
        );
        // A region tag in the request is normalized the same way a
        // history roundtrip would normalize it.
        assert_eq!(
            derive_subtitle_pref(
                &files,
                Some(1),
                SubtitleChoiceSource::SubLangOnly,
                Some("pt-BR")
            ),
            Some(SubtitlePref::Lang("pt-br".to_string()))
        );
    }

    #[test]
    fn derive_subtitle_pref_records_nothing_for_an_automatic_choice() {
        let files = vec![file(0, "Movie.mkv", 900), file(1, "Movie.en.srt", 100)];
        assert_eq!(
            derive_subtitle_pref(&files, Some(1), SubtitleChoiceSource::Automatic, None),
            None
        );
        assert_eq!(
            derive_subtitle_pref(&files, None, SubtitleChoiceSource::Automatic, None),
            None
        );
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

    /// Loopback end-to-end subtitle-selection fixture: a real
    /// librqbit-seeded torrent (one tiny video plus three distinct
    /// subtitle files) is fetched through [`super::play_embedded`]
    /// with a fake player capturing `--sub-file`, so the assertions
    /// compare the *contents* the player was handed, not just argv.
    ///
    /// This lives inside `mod tests` (not `tests/`) because it needs
    /// the crate-private `play_embedded`/`MagnetPlayOptions`. All four
    /// cases run sequentially in one test purely to share one seeder
    /// and fake player; each case's session directory is unique
    /// (`session_dir(infohash)` appends pid/nanos/counter, issue #17),
    /// so cases no longer collide there.
    #[cfg(all(feature = "embedded-torrent", unix))]
    mod subtitle_torrent_fixture {
        use super::*;
        use std::io::IsTerminal as _;
        use std::os::unix::fs::PermissionsExt as _;
        use std::path::Path;

        fn free_port() -> u16 {
            std::net::TcpListener::bind("127.0.0.1:0")
                .expect("bind to probe a free port")
                .local_addr()
                .expect("probe listener addr")
                .port()
        }

        fn marked(marker: &str, len: usize) -> String {
            let mut text = marker.to_string();
            while text.len() < len {
                text.push_str(marker);
            }
            text.truncate(len);
            text
        }

        fn write_fake_player(dir: &Path, log: &Path, snapshot: &Path) -> PathBuf {
            // Named `fake-player`: ending in neither `mpv` nor `vlc`,
            // so Player adds no capture/resume arguments of its own.
            let path = dir.join("fake-player");
            let script = format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n\
                 prev=''\n\
                 for arg in \"$@\"; do\n\
                 \x20 if [ \"$prev\" = '--sub-file' ]; then cp \"$arg\" '{}'; fi\n\
                 \x20 prev=\"$arg\"\n\
                 done\nexit 0\n",
                log.display(),
                snapshot.display()
            );
            std::fs::write(&path, script).expect("write fake player");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .expect("chmod fake player");
            path
        }

        #[allow(
            clippy::too_many_arguments,
            reason = "one shared loopback fixture threaded through every case"
        )]
        /// Remove every session dir for `infohash` under
        /// `<temp>/playr-torrent/` (leaves are `<infohash>-<unique>`,
        /// since issue #17's unpredictable naming).
        fn remove_session_dirs(infohash: &str) {
            let root = std::env::temp_dir().join("playr-torrent");
            let prefix = format!("{infohash}-");
            if let Ok(entries) = std::fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    if name == infohash || name.starts_with(&prefix) {
                        let _ = std::fs::remove_dir_all(entry.path());
                    }
                }
            }
        }

        #[allow(
            clippy::too_many_arguments,
            reason = "loopback fixture case driver; a params struct would obscure the harness"
        )]
        fn run_case(
            player: &Player,
            magnet: &str,
            infohash: &str,
            seeder_addr: SocketAddr,
            sub_lang: Option<&str>,
            sub_pick: Option<usize>,
            log: &Path,
            snapshot: &Path,
        ) -> (Vec<String>, Option<String>, Option<SubtitlePref>) {
            // Start each case from a clean slate for this infohash
            // (the fetcher runs with keep=true, so its unique session
            // dir persists until swept here / at fixture end).
            remove_session_dirs(infohash);
            let _ = std::fs::remove_file(log);
            let _ = std::fs::remove_file(snapshot);

            let initial_peers = [seeder_addr];
            let opts = MagnetPlayOptions {
                player_args: &[],
                audio: false,
                season: None,
                episode: None,
                file_hint: None,
                sub_lang,
                sub_pick,
                keep: true,
                start_secs: None,
                // Loopback only, by construction: the only peer is
                // the seeder and DHT is off, and the magnet carries
                // no tracker (`tr=`) parameters.
                initial_peers: Some(&initial_peers),
                disable_dht: true,
                // Loopback only, as with `disable_dht` above: the
                // engine now self-enforces the VPN gate (issue #16),
                // and this fixture has no VPN by construction.
                vpn_iface: None,
                allow_no_vpn: true,
            };
            let outcome =
                play_embedded(player, magnet, infohash, &opts).expect("loopback playback");

            let argv: Vec<String> = std::fs::read_to_string(log)
                .unwrap_or_default()
                .lines()
                .map(ToOwned::to_owned)
                .collect();
            let handed = snapshot
                .exists()
                .then(|| std::fs::read_to_string(snapshot).expect("read snapshot subtitle"));
            (argv, handed, outcome.subtitle_pref)
        }

        #[test]
        #[allow(
            clippy::too_many_lines,
            reason = "the four sequential cases share one seeder and must not run in parallel (fixed session dir)"
        )]
        fn loopback_torrent_subtitle_selection_hands_the_ranked_winner_to_the_player() {
            let root = tempfile::tempdir().expect("tempdir");
            let content_dir = root.path().join("content");
            std::fs::create_dir_all(&content_dir).expect("content dir");

            let untagged = marked("UNTAGGED-SUBTITLE-MARKER ", 96);
            let english = marked("ENGLISH-SUBTITLE-MARKER ", 64);
            let french = marked("FRENCH-SUBTITLE-MARKER ", 192);
            std::fs::write(content_dir.join("Movie.mkv"), vec![0x5a_u8; 8192])
                .expect("write video");
            std::fs::write(content_dir.join("Movie.srt"), &untagged).expect("write untagged sub");
            std::fs::write(content_dir.join("Movie.en.srt"), &english).expect("write en sub");
            std::fs::write(content_dir.join("Movie.fr.srt"), &french).expect("write fr sub");

            let player_dir = root.path().join("player");
            std::fs::create_dir_all(&player_dir).expect("player dir");
            let log = root.path().join("player-argv.log");
            let snapshot = root.path().join("handed-subtitle.srt");
            let player_path = write_fake_player(&player_dir, &log, &snapshot);
            let player = Player::parse(&player_path.to_string_lossy()).expect("parse fake player");

            // Seeder on its own multi-thread runtime, kept alive in
            // this thread for the whole test. The listen port is
            // probed concretely first: librqbit reports the requested
            // range port, so an ephemeral `0..1` range would yield 0.
            let seeder_runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("seeder runtime");
            let (seeder_session, _seeded, seeder_addr, magnet, infohash) =
                seeder_runtime.block_on(async {
                    let created = librqbit::create_torrent(
                        &content_dir,
                        librqbit::CreateTorrentOptions {
                            piece_length: Some(16_384),
                            ..Default::default()
                        },
                    )
                    .await
                    .expect("create torrent");
                    let torrent_bytes = created.as_bytes().expect("torrent bytes");
                    let infohash = created.info_hash().as_string();
                    let port = free_port();
                    let session = librqbit::Session::new_with_opts(
                        root.path().join("seeder-session"),
                        librqbit::SessionOptions {
                            persistence: None,
                            disable_dht: true,
                            disable_dht_persistence: true,
                            listen_port_range: Some(port..port.saturating_add(1)),
                            enable_upnp_port_forwarding: false,
                            ..Default::default()
                        },
                    )
                    .await
                    .expect("seeder session");
                    // output_folder is the content dir itself:
                    // librqbit joins output_folder/relative_filename
                    // with no torrent-name prefix, so a wrong folder
                    // would hash empty placeholders instead of pieces.
                    let handle = session
                        .add_torrent(
                            librqbit::AddTorrent::TorrentFileBytes(torrent_bytes),
                            Some(librqbit::AddTorrentOptions {
                                output_folder: Some(content_dir.to_string_lossy().into_owned()),
                                overwrite: true,
                                ..Default::default()
                            }),
                        )
                        .await
                        .expect("seed torrent")
                        .into_handle()
                        .expect("seed handle");
                    handle
                        .wait_until_initialized()
                        .await
                        .expect("seeder initialized");
                    let addr = SocketAddr::from((
                        [127, 0, 0, 1],
                        session.tcp_listen_port().expect("seeder listen port"),
                    ));
                    // No `tr=` trackers: the seeder is the only peer.
                    let magnet = format!("magnet:?xt=urn:btih:{infohash}");
                    (session, handle, addr, magnet, infohash)
                });

            // Prompt hazard: with no `--sub-pick` and >1 candidate the
            // production path prompts on stdin when it is a TTY.
            // Under `cargo test` in CI/harness runs stdin is not a
            // TTY, so `None` exercises the automatic path. If stdin
            // *is* a TTY (interactive run), `Some(1)` is equivalent:
            // it picks ranked[0], the automatic winner / prompt
            // default, without waiting for input.
            let auto_pick = if std::io::stdin().is_terminal() {
                Some(1)
            } else {
                None
            };

            // (a) No preference: exact-stem untagged `Movie.srt` is
            // the no-lang tier-1 winner.
            let (argv, handed, pref) = run_case(
                &player,
                &magnet,
                &infohash,
                seeder_addr,
                None,
                auto_pick,
                &log,
                &snapshot,
            );
            assert!(
                argv.iter().any(|arg| arg == "--sub-file"),
                "case (a) argv: {argv:?}"
            );
            assert_eq!(
                handed.as_deref(),
                Some(untagged.as_str()),
                "case (a) no preference should hand the untagged Movie.srt to the player"
            );
            // No explicit choice (automatic, or the TTY-guarded
            // explicit pick 1 of the untagged winner): no memory.
            assert_eq!(pref, None, "case (a) must record no subtitle pref");

            // (b) `--sub-lang fr`: per the tier table in
            // `subtitle::ranked_subtitle_candidates`, tier 2 (exact
            // stem, untagged) outranks tier 3 (stem-key + requested
            // `fr` tag), so the untagged `Movie.srt` still wins over
            // `Movie.fr.srt` — contrary to the naive expectation.
            // This pins the documented behaviour; do not "fix" it here.
            let (argv, handed, pref) = run_case(
                &player,
                &magnet,
                &infohash,
                seeder_addr,
                Some("fr"),
                auto_pick,
                &log,
                &snapshot,
            );
            assert!(
                argv.iter().any(|arg| arg == "--sub-file"),
                "case (b) argv: {argv:?}"
            );
            assert_eq!(
                handed.as_deref(),
                Some(untagged.as_str()),
                "case (b) tier 2 (untagged exact) beats tier 3 (fr tag): untagged Movie.srt expected"
            );
            // `--sub-lang fr` with no pick records the requested
            // language even though the untagged file won. (On a TTY
            // `auto_pick` substitutes an explicit pick 1 for the
            // prompt, which instead records the untagged choice:
            // no memory.)
            let expected_pref_b = if auto_pick.is_some() {
                None
            } else {
                Some(SubtitlePref::Lang("fr".to_string()))
            };
            assert_eq!(pref, expected_pref_b, "case (b) recorded pref");

            // (c) `--sub-pick 2`: ranked without a language is
            // [untagged, fr (larger), en], so position 2 is fr.
            let (argv, handed, pref) = run_case(
                &player,
                &magnet,
                &infohash,
                seeder_addr,
                None,
                Some(2),
                &log,
                &snapshot,
            );
            assert!(
                argv.iter().any(|arg| arg == "--sub-file"),
                "case (c) argv: {argv:?}"
            );
            assert_eq!(
                handed.as_deref(),
                Some(french.as_str()),
                "case (c) pick 2 should hand Movie.fr.srt to the player"
            );
            assert_eq!(
                pref,
                Some(SubtitlePref::Lang("fr".to_string())),
                "case (c) pick 2 must remember the fr tag"
            );

            // (d) `--sub-pick 0`: no subtitle at all.
            let (argv, handed, pref) = run_case(
                &player,
                &magnet,
                &infohash,
                seeder_addr,
                None,
                Some(0),
                &log,
                &snapshot,
            );
            assert!(
                !argv.iter().any(|arg| arg == "--sub-file"),
                "case (d) argv must carry no --sub-file: {argv:?}"
            );
            assert_eq!(handed, None, "case (d) player must receive no subtitle");
            assert_eq!(
                pref,
                Some(SubtitlePref::None),
                "case (d) pick 0 must remember the no-subtitles pref"
            );

            remove_session_dirs(&infohash);
            seeder_runtime.block_on(async {
                seeder_session.stop().await;
            });
        }
    }
}
