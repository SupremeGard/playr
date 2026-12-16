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

use crate::error::{Error, Result};
use crate::history::SubtitlePref;

mod magnet;
mod pick;
mod range;
mod session;
/// Pure subtitle selection (see the module docs); `pub(crate)` so the
/// VISTORA subtitle service can reuse [`subtitle::subtitle_lang_tag`]
/// read-only instead of replicating the tag parse.
pub(crate) mod subtitle;
mod vpn;

pub(crate) use magnet::parse_magnet;
pub(crate) use pick::TorrentFile;
pub(crate) use session::{
    play_magnet, serve_magnet, EmbeddedOutcome, MagnetPlayOptions, MagnetServeOptions,
};
#[cfg(feature = "vistora")]
pub(crate) use session::{
    serve_magnet_subtitled, LiveTorrentStats, ServeSubtitleOptions, ServedMagnet,
};
pub(crate) use vpn::{ensure_vpn, list_interfaces, vpn_present};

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

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: usize, name: &str, len: u64) -> TorrentFile {
        TorrentFile {
            id,
            name: name.to_string(),
            len,
        }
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
}
