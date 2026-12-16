//! Torrent file selection and moderation gates for embedded playback.
//!
//! Picks the playable video file from a torrent's metadata and applies the
//! strict adult-content gate before a file or subtitle is served.

use crate::error::Result;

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
pub(super) fn chosen_file_blocked(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;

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
}
