//! Target classification and yt-dlp format selectors.

use std::path::Path;

/// What to ask yt-dlp for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FormatSpec {
    /// Select the best audio-only stream instead of video.
    pub audio: bool,
    /// Cap the video height in pixels.
    pub quality: Option<u32>,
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
        match self.quality {
            Some(height) => format!("b[height<={height}]/b"),
            None => "b".to_string(),
        }
    }

    /// Best video plus best audio, merged afterwards with ffmpeg.
    #[must_use]
    pub fn merge(&self) -> String {
        if self.audio {
            return "ba/b".to_string();
        }
        match self.quality {
            Some(height) => format!("bv*[height<={height}]+ba/b[height<={height}]"),
            None => "bv*+ba/b".to_string(),
        }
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
/// Local servers (`BitPlay`, a quick `python3 -m http.server`, Jellyfin) already
/// return playable media, so spending a yt-dlp round trip on them is noise.
#[must_use]
pub fn is_local_host(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let authority = authority.rsplit('@').next().unwrap_or(authority);

    // A bracketed IPv6 literal keeps its colons, so strip the port by hand.
    let host = match authority.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(rest),
        None => authority.split(':').next().unwrap_or(authority),
    };

    matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0" | "::1")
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(is_local_host(
            "http://127.0.0.1:3347/api/v1/torrent/x/stream/5"
        ));
        assert!(is_local_host("http://localhost:8000/film.mp4"));
        assert!(is_local_host("http://[::1]:8000/film.mp4"));
        assert!(!is_local_host("https://example.com/film.mp4"));
        assert!(!is_local_host("/home/user/film.mp4"));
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
            quality: Some(720),
        };
        assert_eq!(capped.progressive(), "b[height<=720]/b");
        assert_eq!(capped.merge(), "bv*[height<=720]+ba/b[height<=720]");

        let audio = FormatSpec {
            audio: true,
            quality: Some(1080),
        };
        assert_eq!(audio.progressive(), "ba/b");
        assert_eq!(audio.merge(), "ba/b");
    }
}
