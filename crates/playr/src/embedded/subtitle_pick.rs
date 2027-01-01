use crate::error::{Error, Result};
use crate::history::SubtitlePref;

use super::TorrentFile;
use super::subtitle;

pub(super) fn pick_from_ranked(ranked: &[usize], sub_pick: Option<usize>) -> Result<Option<usize>> {
    match sub_pick {
        Some(0) | None => Ok(None),
        Some(n) if n <= ranked.len() => Ok(Some(ranked[n - 1])),
        Some(n) => Err(Error::SubtitlePickOutOfRange {
            pick: u32::try_from(n).unwrap_or(u32::MAX),
            available: u32::try_from(ranked.len()).unwrap_or(u32::MAX),
        }),
    }
}

pub(super) fn serve_subtitle_index(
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SubtitleChoiceSource {
    ExplicitPick,
    Picker,
    SubLangOnly,
    Automatic,
}

fn normalized_lang_tag(tag: &str) -> String {
    tag.trim().to_ascii_lowercase()
}

pub(super) fn derive_subtitle_pref(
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

#[cfg(feature = "embedded-torrent")]
pub(super) fn prompt_for_subtitle_pick(
    files: &[TorrentFile],
    ranked: &[usize],
    default: Option<usize>,
) -> Option<usize> {
    use std::io::{IsTerminal as _, Write as _};

    if ranked.len() <= 1 || !std::io::stdin().is_terminal() {
        return default;
    }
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
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.en.srt", 100),
            file(2, "Other.srt", 5000),
        ];
        assert_eq!(
            serve_subtitle_index(&files, "Movie.mkv", None, None).expect("no pick"),
            Some(1)
        );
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
