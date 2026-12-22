//! Target classification and yt-dlp format selectors.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use crate::error::{Error, Result};

/// A validated resolution cap in pixels, for `--quality`.
///
/// This is the user-supplied *cap* type (144..=4320); heights advertised by
/// catalogs/subtitles in metadata stay plain `u32`, since real files can be
/// shorter or taller than the accepted cap range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Height(u32);

impl Height {
    /// Smallest accepted cap.
    pub const MIN: u32 = 144;
    /// Largest accepted cap.
    pub const MAX: u32 = 4320;

    /// A cap of `pixels` pixels, when positive. Unchecked against
    /// [`Height::MIN`]..=[`Height::MAX`]; use [`Height::parse_cap`] for
    /// user input.
    #[must_use]
    pub const fn new(pixels: u32) -> Option<Self> {
        if pixels > 0 { Some(Self(pixels)) } else { None }
    }

    /// Pixels in this cap.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Parse and validate a `--quality` value (144..=4320).
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidHeight`] for non-numeric or out-of-range input.
    pub fn parse_cap(text: &str) -> Result<Self> {
        let pixels: u32 = text.trim().parse().map_err(|_| Error::InvalidHeight {
            value: text.to_string(),
        })?;
        Self::try_from(pixels).map_err(|_| Error::InvalidHeight {
            value: text.to_string(),
        })
    }
}

impl fmt::Display for Height {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for Height {
    type Err = Error;

    /// Parses a `--quality` cap; see [`Height::parse_cap`].
    fn from_str(text: &str) -> Result<Self> {
        Self::parse_cap(text)
    }
}

impl TryFrom<u32> for Height {
    type Error = Error;

    /// Converts a pixel count, rejecting values outside 144..=4320.
    fn try_from(pixels: u32) -> Result<Self> {
        if (Self::MIN..=Self::MAX).contains(&pixels) {
            Ok(Self(pixels))
        } else {
            Err(Error::InvalidHeight {
                value: pixels.to_string(),
            })
        }
    }
}

/// What to ask yt-dlp for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FormatSpec {
    /// Select the best audio-only stream instead of video.
    pub audio: bool,
    /// Cap the video height in pixels.
    pub quality: Option<Height>,
}

impl FormatSpec {
    /// Best stream that already contains both video and audio.
    ///
    /// This is what can be handed to a player as a single URL, so it is the
    /// first thing to try.
    #[must_use]
    pub fn progressive(&self) -> String {
        if self.audio {
            return "ba/b".to_string();
        }
        self.quality.map_or_else(
            || "b".to_string(),
            |height| format!("b[height<={height}]/b"),
        )
    }

    /// Best video plus best audio, merged afterwards with ffmpeg.
    #[must_use]
    pub fn merge(&self) -> String {
        if self.audio {
            return "ba/b".to_string();
        }
        self.quality.map_or_else(
            || "bv*+ba/b".to_string(),
            |height| format!("bv*[height<={height}]+ba/b[height<={height}]"),
        )
    }

    /// Unconstrained merge selection, used as a retry when a cap picks a
    /// format the site refuses to serve.
    #[must_use]
    pub fn merge_unconstrained(&self) -> String {
        if self.audio {
            "ba/b".to_string()
        } else {
            "bv*+ba/b".to_string()
        }
    }

    /// Probe used with `-g`: progressive if possible, otherwise the merge
    /// selection, whose two URLs tell us the stream needs muxing.
    ///
    /// # Examples
    ///
    /// ```
    /// use playr::media::FormatSpec;
    ///
    /// assert_eq!(FormatSpec::default().probe(), "b/bv*+ba/b");
    /// ```
    #[must_use]
    pub fn probe(&self) -> String {
        format!("{}/{}", self.progressive(), self.merge())
    }
}

/// Whether the target looks like a local path that exists.
#[must_use]
pub fn is_existing_path(target: &str) -> bool {
    Path::new(target).exists()
}

/// Whether the target carries a URL scheme.
#[must_use]
pub fn is_url(target: &str) -> bool {
    target.contains("://")
}

/// Whether the target is a `BitTorrent` magnet link.
///
/// # Examples
///
/// ```
/// use playr::media::is_magnet;
///
/// assert!(is_magnet("magnet:?xt=urn:btih:abc"));
/// assert!(!is_magnet("https://example.com/a.torrent"));
/// ```
#[must_use]
pub fn is_magnet(target: &str) -> bool {
    target
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("magnet:?"))
}

/// Whether the URL points at a streaming server on this machine.
///
/// Local servers (a torrent streamer, `python3 -m http.server`, Jellyfin) already
/// return playable media, so spending a yt-dlp round trip on them is noise.
///
/// Ambiguous or malformed authorities fail closed (`false`): backslashes,
/// control/whitespace characters, multiple `@` userinfo separators, a
/// malformed bracketed IPv6 host, or a non-numeric port.
#[must_use]
pub fn is_local_host(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if authority.is_empty()
        || authority
            .chars()
            .any(|ch| ch == '\\' || ch.is_control() || ch.is_whitespace())
        || authority.matches('@').count() > 1
    {
        return false;
    }
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let Some((host, port)) = split_host_port(host_port) else {
        return false;
    };
    if let Some(port) = port
        && !port.is_empty()
        && (!port.bytes().all(|byte| byte.is_ascii_digit()) || port.parse::<u16>().is_err())
    {
        return false;
    }
    if host_port.starts_with('[') {
        return host == "::1";
    }
    host.eq_ignore_ascii_case("localhost") || matches!(host, "127.0.0.1" | "0.0.0.0")
}

fn split_host_port(host_port: &str) -> Option<(&str, Option<&str>)> {
    if let Some(bracketed) = host_port.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        let port = match after {
            "" => None,
            rest => Some(rest.strip_prefix(':')?),
        };
        return Some((host, port));
    }
    match host_port.split_once(':') {
        Some((host, port)) if !port.contains(':') => Some((host, Some(port))),
        Some(_) => None,
        None => Some((host_port, None)),
    }
}

/// Whether the URL already points at a media stream a player can open itself.
///
/// Query strings and fragments are ignored, so signed CDN links still match.
///
/// # Examples
///
/// ```
/// use playr::media::is_direct_media;
///
/// assert!(is_direct_media("https://cdn.example.com/a.mp4?token=1"));
/// assert!(!is_direct_media("https://example.com/watch?v=abc"));
/// ```
#[must_use]
pub fn is_direct_media(url: &str) -> bool {
    const EXTENSIONS: &[&str] = &[
        ".mp4", ".m4v", ".mkv", ".webm", ".ogv", ".mov", ".avi", ".flv", ".ts", ".m2ts", ".mpg",
        ".mpeg", ".m3u8", ".mpd", ".mp3", ".m4a", ".aac", ".flac", ".ogg", ".opus", ".wav", ".wma",
    ];

    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    EXTENSIONS.iter().any(|ext| path.ends_with(ext))
}

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "ogv", "avi", "mov", "flv", "wmv", "ts", "m2ts", "mpg", "mpeg",
];

/// Whether `extension`, without a leading dot, is a supported video format.
///
/// Matching is ASCII case-insensitive.
///
/// # Examples
///
/// ```
/// use playr::media::is_video_extension;
///
/// assert!(is_video_extension("MKV"));
/// assert!(!is_video_extension("srt"));
/// ```
#[must_use]
pub fn is_video_extension(extension: &str) -> bool {
    VIDEO_EXTENSIONS
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_extension_helper_matches_the_exact_case_insensitive_set() {
        assert_eq!(VIDEO_EXTENSIONS.len(), 13);
        for extension in [
            "mp4", "m4v", "mkv", "webm", "ogv", "avi", "mov", "flv", "wmv", "ts", "m2ts", "mpg",
            "mpeg",
        ] {
            assert!(is_video_extension(extension), "{extension}");
            let upper = extension.to_ascii_uppercase();
            assert!(is_video_extension(&upper), "{upper}");
            let mixed = format!("{}{}", extension[..1].to_ascii_uppercase(), &extension[1..]);
            assert!(is_video_extension(&mixed), "{mixed}");
        }
        for extension in [
            "", "srt", "jpg", "iso", "mp3", "m4a", "aac", "flac", "ogg", "opus", "wav", "wma",
            "m3u8", "mpd", "mp4x", ".mp4", "mkv ",
        ] {
            assert!(!is_video_extension(extension), "{extension:?}");
        }
    }

    #[test]
    fn detects_direct_media_with_query_strings() {
        assert!(is_direct_media("https://cdn.example.com/a/b.mp4?token=1"));
        assert!(is_direct_media("https://cdn.example.com/live.m3u8#t=10"));
        assert!(is_direct_media("https://cdn.example.com/audio.MP3"));
        assert!(!is_direct_media("https://example.com/movie/12345"));
        assert!(!is_direct_media("https://example.com/watch?v=abc"));
    }

    #[test]
    fn recognises_local_hosts() {
        for url in [
            "http://127.0.0.1:3347/api/v1/torrent/x/stream/5",
            "http://localhost:8000/film.mp4",
            "http://LOCALHOST:8000/film.mp4?token=x#t=1",
            "http://0.0.0.0:9000/film.mkv",
            "http://[::1]:8000/film.mp4",
            "http://[::1]/film.mkv",
            "http://user:pass@127.0.0.1:3347/film.mkv",
            "http://user@localhost:8000/film.mp4",
            "http://user:pass@[::1]:8000/film.mp4",
        ] {
            assert!(is_local_host(url), "{url}");
        }
        for url in [
            "https://example.com/film.mp4",
            "/home/user/film.mp4",
            "http://127.0.0.1@evil.com/film.mp4",
            "http://localhost.evil.com/film.mp4",
            "http://127.0.0.1.evil.com/film.mp4",
        ] {
            assert!(!is_local_host(url), "{url}");
        }
    }

    #[test]
    fn rejects_ambiguous_or_malformed_authorities() {
        for url in [
            "http://evil.com\\@127.0.0.1/film.mkv",
            "http://127.0.0.1\\@evil.com/",
            "http://localhost\\@evil.com/",
            "http://127.0.0.1:80@evil.com/",
            "http://evil.com@foo@127.0.0.1/",
            "http://evil.com\t@127.0.0.1/film.mkv",
            "http://evil.com\n@127.0.0.1/film.mkv",
            "http://127.0.0.1:abc/film.mkv",
            "http://127.0.0.1:70000/film.mkv",
            "http://[::1]evil.com/film.mkv",
            "http://[::1/film.mkv",
            "http://[localhost]/film.mkv",
            "http://[127.0.0.1]/film.mkv",
            "http://::1/film.mkv",
        ] {
            assert!(!is_local_host(url), "must fail closed: {url:?}");
        }
    }

    #[test]
    fn recognises_urls() {
        assert!(is_url("https://example.com"));
        assert!(is_url("rtsp://host/stream"));
        assert!(!is_url("/home/user/film.mkv"));
        assert!(!is_url("film.mkv"));
    }

    #[test]
    fn recognises_magnet_links() {
        assert!(is_magnet("magnet:?xt=urn:btih:abc&dn=Sintel"));
        assert!(is_magnet("MAGNET:?xt=urn:btih:abc"));
        assert!(!is_magnet("https://example.com/a.torrent"));
        assert!(!is_magnet("Sintel"));
    }

    #[test]
    fn builds_selectors() {
        let spec = FormatSpec::default();
        assert_eq!(spec.progressive(), "b");
        assert_eq!(spec.merge(), "bv*+ba/b");
        assert_eq!(spec.probe(), "b/bv*+ba/b");

        let capped = FormatSpec {
            audio: false,
            quality: Height::new(720),
        };
        assert_eq!(capped.progressive(), "b[height<=720]/b");
        assert_eq!(capped.merge(), "bv*[height<=720]+ba/b[height<=720]");

        let audio = FormatSpec {
            audio: true,
            quality: Height::new(1080),
        };
        assert_eq!(audio.progressive(), "ba/b");
        assert_eq!(audio.merge(), "ba/b");
    }

    #[test]
    fn height_parses_only_the_supported_cap_range() {
        assert_eq!(Height::parse_cap("720").expect("valid").get(), 720);
        assert_eq!(Height::parse_cap(" 144 ").expect("min").get(), 144);
        assert_eq!(Height::parse_cap("4320").expect("max").get(), 4320);
        assert!(Height::parse_cap("143").is_err());
        assert!(Height::parse_cap("4321").is_err());
        assert!(Height::parse_cap("abc").is_err());
        assert!(Height::parse_cap("").is_err());
        assert_eq!("1080".parse::<Height>().expect("fromstr").get(), 1080);
        assert_eq!(Height::new(0), None);
        assert_eq!(Height::try_from(720_u32).expect("valid").get(), 720);
        assert!(Height::try_from(0_u32).is_err());
    }
}
